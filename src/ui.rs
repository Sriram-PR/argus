use crate::config::{self, Check, Config};
use crate::state::{self, AppState, Status};
use crate::{awake, checks, fix, leftovers, maint, optimize, tray, update};
use eframe::egui::{self, Align, Color32, CornerRadius, FontFamily, FontId, Layout, Margin, RichText, Sense, Stroke, UiBuilder, Vec2};
use std::sync::mpsc::{self, Receiver};
use std::time::{Duration, Instant};

pub const WINDOW_MUTEX: &str = "Local\\argus-window";
pub const TITLE: &str = "argus";

// Monochrome with one red: white marks what's fine or selected, red is reserved for problems.
const BG: Color32 = Color32::from_rgb(12, 12, 13);
const PANEL: Color32 = Color32::from_rgb(17, 17, 18);
const HOVER: Color32 = Color32::from_rgb(25, 25, 27);
const FG: Color32 = Color32::from_rgb(238, 238, 236);
const DIM: Color32 = Color32::from_rgb(138, 138, 142);
const FAINT: Color32 = Color32::from_rgb(74, 74, 78);
const LINE: Color32 = Color32::from_rgb(38, 38, 41);
const ACCENT: Color32 = FG;
const SIGNAL: Color32 = Color32::from_rgb(255, 69, 46);

const ROW_H: f32 = 30.0;
/// Shared width for the label column on Maintenance, so values line up across sections.
const LABEL_W: f32 = 260.0;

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
    ("chrono", "dates and times", "MIT or Apache-2.0"),
    ("Sophia Script / WinUtil", "Windows tweak references (Optimize tab)", "MIT"),
];

fn semibold(size: f32) -> FontId { FontId::new(size, FontFamily::Name("semi".into())) }
fn sans(size: f32) -> FontId { FontId::proportional(size) }

/// Segoe Fluent Icons (or MDL2 Assets on Windows 10), loaded from Windows rather than bundled.
static ICONS: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
fn icon_font(size: f32) -> FontId { FontId::new(size, FontFamily::Name("icons".into())) }

mod icon {
    pub const OVERVIEW: char = '\u{E80F}';
    pub const CHECKS: char = '\u{E9D5}';
    pub const FINDINGS: char = '\u{EA80}';
    pub const MAINTENANCE: char = '\u{E90F}';
    pub const OPTIMIZE: char = '\u{E945}';
    pub const CLEANUP: char = '\u{EA99}';
    pub const LOG: char = '\u{E81C}';
    pub const SETTINGS: char = '\u{E713}';
    pub const REFRESH: char = '\u{E72C}';
    pub const DELETE: char = '\u{E74D}';
    pub const EDIT: char = '\u{E70F}';
    pub const FOLDER: char = '\u{E838}';
    pub const EXTERNAL: char = '\u{E8A7}';
    pub const CLOSE: char = '\u{E711}';
    pub const MUTE: char = '\u{E74F}';
    pub const UNMUTE: char = '\u{E767}';
    pub const HIDE: char = '\u{ED1A}';
    pub const SHOW: char = '\u{E890}';
    pub const UNDO: char = '\u{E7A7}';
    pub const SEARCH: char = '\u{E721}';
    pub const DOC: char = '\u{E8A5}';
    pub const SYNC: char = '\u{E895}';
    pub const DOWNLOAD: char = '\u{E896}';
    pub const PLAY: char = '\u{E768}';
    pub const RIGHT: char = '\u{E76C}';
    pub const DOWN: char = '\u{E70D}';
    pub const SHIELD: char = '\u{EA18}';
}


#[derive(PartialEq, Clone, Copy)]
enum Tab {
    Overview,
    Checks,
    Findings,
    Maintenance,
    Optimize,
    Cleanup,
    Log,
    Settings,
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
    RefreshOptimize,
}

struct Pending {
    id: String,
    name: String,
    kind: &'static str,
    plan: fix::Plan,
    wait_minutes: u32,
    after: After,
    ask_restore_point: bool,
}

struct ConsoleState {
    title: String,
    lines: Vec<String>,
    done: Option<Result<(), String>>,
    rx: Receiver<String>,
}

struct Running {
    id: String,
    name: String,
    after: After,
    rx: Receiver<Result<String, String>>,
}

struct SessionActivity {
    name: String,
    started: chrono::DateTime<chrono::Local>,
    result: Option<Result<String, String>>,
    memory_before: Option<u64>,
    memory_after: Option<u64>,
    states_before: Option<std::collections::HashMap<&'static str, optimize::TweakState>>,
    changed_states: Option<Vec<String>>,
}

type Job<T> = Option<Receiver<Result<T, String>>>;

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
    activity: Vec<SessionActivity>,
    activity_open: bool,
    message: Option<String>,
    startup_enabled: bool,
    info: Option<Result<maint::Info, String>>,
    info_job: Job<maint::Info>,
    drivers: Option<Vec<maint::Driver>>,
    drivers_job: Job<Vec<maint::Driver>>,
    hardware: Option<Result<usize, String>>,
    hardware_job: Job<usize>,
    leftovers: Option<Vec<leftovers::Leftover>>,
    leftovers_job: Job<Vec<leftovers::Leftover>>,
    tweak_states: std::collections::HashMap<&'static str, optimize::TweakState>,
    mem_info: Option<optimize::MemInfo>,
    top_procs: Vec<optimize::ProcMem>,
    show_top_procs: bool,
    collapsed_opt_cats: std::collections::HashSet<&'static str>,
    power_scheme: Option<String>,
    opt_refreshed: bool,
    opt_search: String,
    rp_job: Job<Option<optimize::RestorePointInfo>>,
    rp_status: Option<Result<Option<optimize::RestorePointInfo>, String>>,
    rp_checked_for: Option<String>,
    console: Option<ConsoleState>,
    show_ignored: bool,
    open_groups: std::collections::HashSet<String>,
    show_all_drivers: bool,
    show_credits: bool,
    pending_preset: Option<&'static config::Preset>,
    update: Option<Result<Option<update::Release>, String>>,
    update_job: Job<Option<update::Release>>,
    show_font_license: bool,
    caption_set: bool,
}

impl App {
    fn new(ctx: &egui::Context, tab: Tab) -> Self {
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
            activity: Vec::new(),
            activity_open: false,
            message: None,
            startup_enabled: startup_entry_enabled(),
            info: None,
            info_job: None,
            drivers: None,
            drivers_job: None,
            hardware: None,
            hardware_job: None,
            leftovers: None,
            leftovers_job: None,
            tweak_states: std::collections::HashMap::new(),
            mem_info: None,
            top_procs: Vec::new(),
            show_top_procs: false,
            collapsed_opt_cats: std::collections::HashSet::new(),
            power_scheme: None,
            opt_refreshed: false,
            opt_search: String::new(),
            rp_job: None,
            rp_status: None,
            rp_checked_for: None,
            console: None,
            show_ignored: false,
            open_groups: Default::default(),
            show_all_drivers: false,
            show_credits: false,
            pending_preset: None,
            update: None,
            update_job: None,
            show_font_license: false,
            caption_set: false,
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


    fn refresh_optimize(&mut self) {
        self.mem_info = optimize::memory_info();
        if self.show_top_procs {
            self.top_procs = optimize::top_memory_processes(8);
        }
        self.power_scheme = optimize::active_power_scheme();
        self.tweak_states.clear();
        for t in optimize::TWEAKS {
            self.tweak_states.insert(t.id, optimize::read_state(t.id));
        }
        self.opt_refreshed = true;
    }

    fn activity_drawer(&mut self, ui: &mut egui::Ui) {
        let progress = ui.ctx().animate_bool(egui::Id::unique("activity-slide"), self.activity_open);
        let width = 34.0 + 326.0 * progress;
        egui::Panel::right("session-activity")
            .exact_size(width)
            .resizable(false)
            .frame(egui::Frame::new().fill(PANEL).stroke(Stroke::new(1.0, LINE))
                .inner_margin(Margin::symmetric(if progress > 0.65 { 16 } else { 2 }, 0)))
            .show(ui, |ui| {
                ui.add_space(18.0);
                if progress <= 0.65 {
                    let response = ui.add(egui::Button::new("‹").frame(false).sense(Sense::click_and_drag()));
                    if response.clicked() || response.drag_delta().x.abs() > 12.0 {
                        self.activity_open = if response.dragged() { response.drag_delta().x < 0.0 } else { !self.activity_open };
                    }
                    response.on_hover_text("Open or close session activity");
                    return;
                }
                ui.horizontal(|ui| {
                    ui.label(RichText::new("CURRENT SESSION").font(semibold(10.0)).color(DIM).extra_letter_spacing(1.2));
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        if icon_button(ui, icon::CLOSE, "Close session activity").clicked() {
                            self.activity_open = false;
                        }
                    });
                });
                ui.label(RichText::new("Session activity").font(semibold(23.0)).color(FG));
                ui.add(egui::Label::new(RichText::new("Actions started in this window.").font(sans(12.0)).color(DIM)).wrap());
                ui.add_space(16.0);
                let running = self.activity.iter().filter(|e| e.result.is_none()).count();
                let failed = self.activity.iter().filter(|e| matches!(e.result, Some(Err(_)))).count();
                let completed = self.activity.len().saturating_sub(running + failed);
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 6.0;
                    for (label, count, color) in [("Completed", completed, FG), ("Running", running, DIM), ("Failed", failed, if failed > 0 { SIGNAL } else { DIM })] {
                        egui::Frame::new().fill(BG).stroke(Stroke::new(1.0, LINE))
                            .corner_radius(CornerRadius::same(4)).inner_margin(Margin::same(9)).show(ui, |ui| {
                            ui.label(RichText::new(count.to_string()).font(semibold(20.0)).color(color));
                            ui.label(RichText::new(label).font(sans(10.5)).color(DIM));
                        });
                    }
                });
                ui.add_space(18.0);
                group_heading(ui, "Action history");
                ui.add_space(6.0);
                hline(ui);
                egui::ScrollArea::vertical().id_salt("activity-history").show(ui, |ui| {
                    if self.activity.is_empty() {
                        ui.add_space(12.0);
                        egui::Frame::new().fill(BG).stroke(Stroke::new(1.0, LINE))
                            .corner_radius(CornerRadius::same(4)).inner_margin(Margin::same(14)).show(ui, |ui| {
                            ui.label(RichText::new("No activity yet").font(semibold(14.0)).color(FG));
                            ui.add_space(4.0);
                            ui.add(egui::Label::new(RichText::new("Actions will appear here after you run them.").font(sans(12.0)).color(DIM)).wrap());
                        });
                    }
                    for (index, entry) in self.activity.iter().enumerate().rev() {
                        ui.add_space(10.0);
                        egui::Frame::new().fill(BG).stroke(Stroke::new(1.0, LINE))
                            .corner_radius(CornerRadius::same(4)).inner_margin(Margin::same(12)).show(ui, |ui| {
                            ui.set_width(ui.available_width());
                            ui.horizontal(|ui| {
                                let (status, color) = match &entry.result {
                                    None => ("Running", DIM),
                                    Some(Ok(_)) => ("Completed", FG),
                                    Some(Err(_)) => ("Failed", SIGNAL),
                                };
                                pill_tag(ui, status, color);
                                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                    ui.label(RichText::new(entry.started.format("%H:%M:%S").to_string()).font(sans(11.0)).color(DIM));
                                });
                            });
                            ui.add_space(6.0);
                            ui.add(egui::Label::new(RichText::new(&entry.name).font(semibold(14.0)).color(FG)).wrap());
                            if let Some(Err(e)) = &entry.result {
                                ui.add(egui::Label::new(RichText::new(e).font(sans(12.0)).color(SIGNAL)).wrap());
                            }
                            if entry.changed_states.is_some() || entry.memory_after.is_some() {
                                ui.add_space(8.0);
                                hline(ui);
                                ui.push_id(index, |ui| {
                                    egui::CollapsingHeader::new("Observed results").default_open(false).show(ui, |ui| {
                                        if let Some(changes) = &entry.changed_states {
                                            ui.add(egui::Label::new(RichText::new(format!("{} observed setting states changed", changes.len())).font(sans(12.0)).color(FG)).wrap());
                                            for change in changes {
                                                ui.add(egui::Label::new(RichText::new(change).font(sans(11.5)).color(DIM)).wrap());
                                            }
                                        }
                                        if let (Some(before), Some(after)) = (entry.memory_before, entry.memory_after) {
                                            let delta = after as i64 - before as i64;
                                            ui.add(egui::Label::new(RichText::new(format!("Available RAM: {before} → {after} MB ({delta:+} MB)")).font(sans(12.0)).color(DIM)).wrap());
                                        }
                                    });
                                });
                            }
                        });
                    }
                });
            });
    }

    fn start_streaming(&mut self, ctx: &egui::Context, p: Pending) {
        let profile = p.id.starts_with("profile-");
        if profile {
            self.refresh_optimize();
        }
        self.activity.push(SessionActivity {
            name: p.name.clone(),
            started: chrono::Local::now(),
            result: None,
            memory_before: if profile { self.mem_info.as_ref().map(|m| m.avail_mb) } else { None },
            memory_after: None,
            states_before: if profile { Some(self.tweak_states.clone()) } else { None },
            changed_states: None,
        });
        if profile {
            self.activity_open = true;
        }
        if p.after == After::RefreshOptimize && p.id != "opt-trim-ram" && p.id != "opt-restore-point" && !p.id.starts_with("kill-") {
            if let Ok(path) = optimize::save_backup(&p.name) {
                state::log("INFO", format!("Saved optimize backup to {}", path.display()));
            }
        }
        let (id, name, kind, plan, wait, after) = (p.id, p.name, p.kind, p.plan, p.wait_minutes, p.after);
        let (line_tx, line_rx) = mpsc::channel();
        let (done_tx, done_rx) = mpsc::channel();
        let ctx2 = ctx.clone();
        let name_bg = name.clone();
        std::thread::spawn(move || {
            let res = fix::run_streaming(&id, &name_bg, kind, &plan, wait, |line| {
                let _ = line_tx.send(line);
                ctx2.request_repaint();
            });
            let _ = done_tx.send(res);
            ctx2.request_repaint();
        });
        self.console = Some(ConsoleState { title: name.clone(), lines: vec![], done: None, rx: line_rx });
        self.message = Some(format!("Running: {name}…"));
        self.actions.push(Running { id: "stream".into(), name, after, rx: done_rx });
    }

    fn scan_leftovers(&mut self, ctx: &egui::Context) {
        if self.leftovers_job.is_none() {
            let ignored = self.st.ignored_leftovers.clone();
            self.leftovers_job = Some(spawn_job(ctx, move || Ok(leftovers::scan(&ignored))));
        }
    }

    fn is_running(&self, id: &str) -> bool { self.actions.iter().any(|a| a.id == id) }

    fn reload_state(&mut self) {
        self.st = state::load();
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
    }

    fn poll(&mut self, ctx: &egui::Context) {
        if let Some(rx) = &self.running {
            if let Ok(r) = rx.try_recv() {
                self.running = None;
                self.message = Some(match r {
                    Ok(o) if o.new_issues.is_empty() && o.new_findings.is_empty() => "Checked. Nothing new.".into(),
                    Ok(o) => format!("Checked. {} new problem(s), {} new finding(s).", o.new_issues.len(), o.new_findings.len()),
                    Err(e) => format!("Check failed: {e}"),
                });
                self.reload_state();
            }
        }
        let mut finished = vec![];
        self.actions.retain(|a| match a.rx.try_recv() {
            Ok(r) => {
                finished.push((a.id.clone(), a.name.clone(), a.after, r));
                false
            }
            Err(mpsc::TryRecvError::Empty) => true,
            Err(mpsc::TryRecvError::Disconnected) => false,
        });
        if let Some(c) = &mut self.console {
            while let Ok(line) = c.rx.try_recv() {
                c.lines.push(line);
            }
        }
        if let Some(rx) = &self.rp_job {
            if let Ok(r) = rx.try_recv() {
                self.rp_status = Some(r);
                self.rp_job = None;
            }
        }
        for (id, name, after, r) in finished {
            if let Some(entry) = self.activity.iter_mut().rev().find(|e| e.name == name && e.result.is_none()) {
                entry.result = Some(r.as_ref().map(|_| "Completed".to_string()).map_err(|e| e.clone()));
            }
            if let Some(c) = &mut self.console {
                if c.done.is_none() && c.title == name {
                    c.done = Some(r.as_ref().map(|_| ()).map_err(|e| e.clone()));
                }
            }
            match after {
                After::Recheck => {
                    self.message = Some(match r {
                        Ok(_) => format!("Fixed: {name}. Re-checking."),
                        Err(e) => format!("Fix failed for {name}: {e}"),
                    });
                    self.start_check(ctx);
                }
                After::RefreshMaint => {
                    let ok = r.is_ok();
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
                    if let Some(p) = id.strip_prefix("restore-") {
                        if ok || gone {
                            let p = p.to_string();
                            let _ = state::update(|s| s.deleted_leftovers.retain(|d| *d != p));
                        }
                        self.reload_state();
                        if self.leftovers.is_some() {
                            self.scan_leftovers(ctx);
                        }
                    }
                    self.message = Some(match r {
                        Ok(t) => format!("{name}: {}", t.lines().skip(1).filter(|l| !l.trim().is_empty()).last().unwrap_or("done").trim()),
                        Err(e) => format!("{name} failed: {}", e.trim_start_matches("FAILED: ")),
                    });
                    self.refresh_info(ctx);
                }
                After::RefreshOptimize => {
                    self.message = Some(match r {
                        Ok(_) => format!("{name}: done."),
                        Err(e) => format!("{name} failed: {}", e.trim_start_matches("FAILED: ")),
                    });
                    self.refresh_optimize();
                    if let Some(entry) = self.activity.iter_mut().rev().find(|e| e.name == name) {
                        if let Some(before) = &entry.states_before {
                            entry.changed_states = Some(optimize::TWEAKS.iter().filter_map(|t| {
                                let old = before.get(t.id)?;
                                let new = self.tweak_states.get(t.id)?;
                                (old != new).then(|| format!("{} · {old:?} → {new:?}", t.name))
                            }).collect());
                            entry.memory_after = self.mem_info.as_ref().map(|m| m.avail_mb);
                        }
                    }
                }
            }
        }
        if let Some(rx) = &self.info_job {
            if let Ok(r) = rx.try_recv() {
                self.info = Some(r);
                self.info_job = None;
            }
        }
        if let Some(rx) = &self.drivers_job {
            if let Ok(r) = rx.try_recv() {
                self.drivers = r.ok();
                self.drivers_job = None;
            }
        }
        if let Some(rx) = &self.update_job {
            if let Ok(r) = rx.try_recv() {
                self.update = Some(r);
                self.update_job = None;
            }
        }
        if let Some(rx) = &self.leftovers_job {
            if let Ok(r) = rx.try_recv() {
                self.leftovers = r.ok();
                self.leftovers_job = None;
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
            if self.tab == Tab::Optimize {
                self.mem_info = optimize::memory_info();
                if self.show_top_procs {
                    self.top_procs = optimize::top_memory_processes(8);
                }
            }
        }
        ctx.request_repaint_after(Duration::from_secs(2));
    }

    fn sidebar(&mut self, ui: &mut egui::Ui) {
        ui.add_space(6.0);
        ui.horizontal(|ui| {
            ui.add_space(10.0);
            let (mark, _) = ui.allocate_exact_size(Vec2::splat(10.0), Sense::hover());
            ui.painter().rect_filled(mark, CornerRadius::ZERO, SIGNAL);
            ui.add_space(4.0);
            ui.label(RichText::new(TITLE).font(semibold(18.0)).color(FG));
        });
        ui.add_space(26.0);

        let nf = self.st.counts().2;
        for (t, glyph, label) in [
            (Tab::Overview, icon::OVERVIEW, "Overview"),
            (Tab::Checks, icon::CHECKS, "Checks"),
            (Tab::Findings, icon::FINDINGS, "Findings"),
            (Tab::Maintenance, icon::MAINTENANCE, "Maintenance"),
            (Tab::Optimize, icon::OPTIMIZE, "Optimize"),
            (Tab::Cleanup, icon::CLEANUP, "Cleanup"),
            (Tab::Log, icon::LOG, "Log"),
            (Tab::Settings, icon::SETTINGS, "Settings"),
        ] {
            let badge = (t == Tab::Findings && nf > 0).then(|| nf.to_string());
            if nav_item(ui, self.tab == t, glyph, label, badge.as_deref()) {
                self.tab = t;
            }
        }

        ui.with_layout(Layout::bottom_up(Align::Min), |ui| {
            ui.add_space(6.0);
            let w = ui.available_width() - 20.0;
            ui.horizontal(|ui| {
                ui.add_space(10.0);
                if self.running.is_some() {
                    ui.add_sized(Vec2::new(w, 30.0), egui::Label::new(RichText::new("Checking…").font(sans(13.0)).color(DIM)));
                } else if ui.add(flat_button("Check now", false).icon(icon::REFRESH).width(w)).clicked() {
                    let ctx = ui.ctx().clone();
                    self.start_check(&ctx);
                }
            });
            ui.add_space(14.0);
            let (ch, cc, _) = self.st.counts();
            let problems = ch + cc;
            let last = self.st.last_run.map(|t| t.format("%H:%M").to_string()).unwrap_or_else(|| "never".into());
            let next = match (state::SingleInstance::is_running(tray::TRAY_MUTEX), self.st.next_run) {
                (true, Some(n)) => format!("Next {}", n.format("%H:%M")),
                (true, None) => "Next check not set".into(),
                (false, _) => "Tray app closed".into(),
            };
            let status_row = |ui: &mut egui::Ui, text: &str, color: Color32| {
                ui.horizontal(|ui| {
                    ui.add_space(10.0);
                    ui.label(RichText::new(text).font(sans(11.5)).color(color));
                });
            };
            status_row(ui, &next, DIM);
            status_row(ui, &format!("Checked {last}"), DIM);
            ui.horizontal(|ui| {
                ui.add_space(10.0);
                let (dot, _) = ui.allocate_exact_size(Vec2::splat(8.0), Sense::hover());
                let (color, text) = if problems > 0 { (SIGNAL, format!("{problems} problem{}", if problems == 1 { "" } else { "s" })) } else { (FG, "All clear".into()) };
                ui.painter().rect_filled(dot.shrink(1.0), CornerRadius::same(1), color);
                ui.label(RichText::new(text).font(sans(12.0)).color(color));
            });
            ui.add_space(12.0);
            ui.horizontal(|ui| {
                ui.add_space(10.0);
                let (r, _) = ui.allocate_exact_size(Vec2::new(w, 1.0), Sense::hover());
                ui.painter().rect_filled(r, CornerRadius::ZERO, LINE);
            });
        });
    }

    fn page_title(&self) -> &'static str {
        match self.tab {
            Tab::Overview => "Overview",
            Tab::Checks => "Checks",
            Tab::Findings => "Findings",
            Tab::Maintenance => "Maintenance",
            Tab::Optimize => "Optimize",
            Tab::Cleanup => "Cleanup",
            Tab::Log => "Log",
            Tab::Settings => "Settings",
        }
    }

    fn page_subtitle(&self) -> Option<&'static str> {
        match self.tab {
            Tab::Overview => None,
            Tab::Checks => Some("Settings argus watches on a schedule, with confirm-first fixes."),
            Tab::Findings => Some("New apps, drivers, services, scheduled tasks and hardware errors."),
            Tab::Maintenance => Some("Defender, Windows Update, hardware errors, gaming and drivers."),
            Tab::Optimize => Some("Reversible Windows tuning, Potato PC presets, power plan and manual memory trim."),
            Tab::Cleanup => Some("Folders left behind by removed apps, deleted to the Recycle Bin."),
            Tab::Log => Some("Recent checks, findings, fixes and maintenance runs."),
            Tab::Settings => Some("Timing, gaming, Keep awake, notifications, keyboard and updates."),
        }
    }

    fn overview_page(&mut self, ui: &mut egui::Ui) {
        let ctx = ui.ctx().clone();
        if self.info.is_none() || self.hardware.is_none() {
            self.refresh_info(&ctx);
        }
        let now = chrono::Local::now();
        let mut go: Option<Tab> = None;
        let (ch, cc, nf) = self.st.counts();
        let problems = ch + cc;
        let total = self.cfg.as_ref().map(|c| c.checks.len()).unwrap_or(0);
        let w = ui.available_width();

        ui.horizontal_top(|ui| {
            let left_w = (w * 0.4).max(260.0);
            fixed_top(ui, left_w, |ui| {
                let (headline, color) = if problems == 0 { ("All clear.".to_string(), FG) } else { (format!("{problems} problem{}.", if problems == 1 { "" } else { "s" }), SIGNAL) };
                ui.label(RichText::new(headline).font(semibold(44.0)).color(color));
                ui.add_space(2.0);
                let detail = match (ch, cc) {
                    (0, 0) => format!("All {total} checks are as you set them."),
                    (c, 0) => format!("{c} setting{} changed back.", if c == 1 { "" } else { "s" }),
                    (0, n) => format!("{n} check{} couldn't run.", if n == 1 { "" } else { "s" }),
                    (c, n) => format!("{c} changed back, {n} couldn't run."),
                };
                ui.label(RichText::new(detail).font(sans(15.0)).color(FG));
                let last = self.st.last_run.map(|t| format!("Checked {}", t.format("%H:%M"))).unwrap_or_else(|| "Not checked yet".into());
                let next = self.st.next_run.filter(|_| state::SingleInstance::is_running(tray::TRAY_MUTEX)).map(|n| format!("  ·  next {}", n.format("%H:%M"))).unwrap_or_default();
                ui.label(RichText::new(format!("{last}{next}")).font(sans(13.0)).color(DIM));
            });
            ui.add_space(32.0);
            fixed_top(ui, (w - left_w - 32.0).max(200.0), |ui| {
                if let Some(id) = self.check_matrix(ui) {
                    self.search = id;
                    go = Some(Tab::Checks);
                }
            });
        });

        ui.add_space(34.0);
        ui.horizontal(|ui| {
            group_heading(ui, "Check runs");
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                ui.label(RichText::new("last 7 days").font(sans(12.0)).color(FAINT));
            });
        });
        hline(ui);
        ui.add_space(10.0);
        timeline(ui, &self.st.runs, now);

        ui.add_space(30.0);
        hline(ui);
        let p = maint::pause();
        let defender = self.info.as_ref().and_then(|i| i.as_ref().ok()).and_then(|i| i.defender.clone());
        let latest = self.st.findings.iter().find(|f| !f.dismissed).map(|f| f.text.split(", runs ").next().unwrap_or(&f.text).to_string());
        let mut figures = vec![Figure {
            value: nf.to_string(),
            unit: "",
            label: if nf == 1 { "new finding" } else { "new findings" }.into(),
            note: latest.unwrap_or_else(|| "nothing new".into()),
            gauge: None,
            bad: false,
            tab: Tab::Findings,
        }];
        figures.push(match (p.active(), p.start, p.end) {
            (true, start, Some(end)) => {
                let left = (end - now).num_days().max(0);
                let span = start.map(|s| (end - s).num_days().max(1)).unwrap_or(35);
                Figure {
                    value: left.to_string(),
                    unit: if left == 1 { "day" } else { "days" },
                    label: "updates stay paused".into(),
                    note: format!("until {}", end.format("%d %b")),
                    gauge: Some(left as f32 / span as f32),
                    bad: left <= 3,
                    tab: Tab::Maintenance,
                }
            }
            _ => Figure { value: "Off".into(), unit: "", label: "update pause".into(), note: maint::install_mode(), gauge: None, bad: false, tab: Tab::Maintenance },
        });
        figures.push(match defender {
            Some(d) if !d.rtp => Figure { value: "Off".into(), unit: "", label: "Defender protection".into(), note: "real-time protection is off".into(), gauge: None, bad: true, tab: Tab::Maintenance },
            Some(d) => {
                let hours = d.full.map(|t| (now - t).num_hours().max(0));
                let (value, unit) = match hours {
                    Some(h) if h >= 48 => ((h / 24).to_string(), "days"),
                    Some(h) => (h.to_string(), "h"),
                    None => ("—".into(), ""),
                };
                Figure {
                    value,
                    unit,
                    label: "since full scan".into(),
                    note: d.sig_updated.map(|t| format!("definitions {}", short_ago(now, t))).unwrap_or_default(),
                    gauge: hours.map(|h| 1.0 - (h as f32 / (24.0 * 30.0)).min(1.0)),
                    bad: false,
                    tab: Tab::Maintenance,
                }
            }
            None => Figure { value: "…".into(), unit: "", label: "Defender".into(), note: "reading".into(), gauge: None, bad: false, tab: Tab::Maintenance },
        });
        figures.push(Figure {
            value: match &self.hardware {
                Some(Ok(n)) => n.to_string(),
                _ => "…".into(),
            },
            unit: "",
            label: "hardware errors".into(),
            note: "corrected, last 30 days".into(),
            gauge: None,
            bad: false,
            tab: Tab::Maintenance,
        });
        if let Some(t) = figure_row(ui, &figures) {
            go = Some(t);
        }
        hline(ui);

        ui.add_space(22.0);
        let s = &self.st.settings;
        let awake = match awake::wanted(s, now) {
            awake::Want::Off => "off".to_string(),
            w => format!(
                "{}{}",
                if w == awake::Want::SystemAndDisplay { "PC and screen" } else { "PC only" },
                s.awake_until.map(|u| format!(", until {}", u.format("%H:%M"))).unwrap_or_default()
            ),
        };
        let cleanup = match &self.leftovers {
            Some(l) if l.is_empty() => "nothing left behind".to_string(),
            Some(l) => format!("{} folders, {}", l.len(), leftovers::human_size(l.iter().map(|x| x.bytes).sum())),
            None => "not scanned yet".into(),
        };
        for (title, detail, tab) in [("Keep awake", awake, Tab::Settings), ("Leftover folders", cleanup, Tab::Cleanup)] {
            if minor_row(ui, title, &detail) {
                go = Some(tab);
            }
        }

        if let Some(t) = go {
            self.tab = t;
        }
    }

    /// One square per check, a row per group, so every check's state shows at once. Returns a clicked check's name.
    fn check_matrix(&self, ui: &mut egui::Ui) -> Option<String> {
        let cfg = self.cfg.as_ref().ok()?;
        let mut clicked = None;
        let mut groups: Vec<&str> = vec![];
        for c in &cfg.checks {
            if !groups.contains(&c.group.as_str()) {
                groups.push(&c.group);
            }
        }
        let (cell, gap, label_w) = (14.0, 5.0, 130.0);
        ui.label(RichText::new("Every check, one square each").font(sans(13.0)).color(DIM));
        ui.add_space(8.0);
        for g in groups {
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = gap;
                fixed(ui, label_w, |ui| {
                    ui.label(RichText::new(g.to_uppercase()).font(semibold(10.5)).color(DIM).extra_letter_spacing(1.2));
                });
                for c in cfg.checks.iter().filter(|c| c.group == g) {
                    let r = self.st.result(&c.id);
                    let muted = self.st.is_muted(&c.id);
                    let (rect, resp) = ui.allocate_exact_size(Vec2::splat(cell), Sense::click());
                    let p = ui.painter();
                    let (status, fill) = match (muted, r.map(|r| r.status)) {
                        (true, _) => ("muted", None),
                        (_, None) => ("not checked yet", Some(FAINT)),
                        (_, Some(Status::Ok)) => ("fine", Some(FG.gamma_multiply(0.8))),
                        (_, Some(Status::Changed)) => ("changed back", Some(SIGNAL)),
                        (_, Some(Status::CantCheck)) => ("couldn't check", Some(SIGNAL)),
                    };
                    match fill {
                        Some(f) => {
                            p.rect_filled(rect, CornerRadius::same(1), f);
                        }
                        None => {
                            p.rect_stroke(rect.shrink(0.5), CornerRadius::same(1), Stroke::new(1.0, FAINT), egui::StrokeKind::Inside);
                        }
                    }
                    if resp.hovered() {
                        p.rect_stroke(rect.expand(2.0), CornerRadius::same(2), Stroke::new(1.0, FG), egui::StrokeKind::Outside);
                        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
                    }
                    let detail = r.filter(|r| r.status != Status::Ok).map(|r| format!("\n{}", r.detail)).unwrap_or_default();
                    if resp.on_hover_text(format!("{}\n{status}{detail}", c.name)).clicked() {
                        clicked = Some(c.name.clone());
                    }
                }
            });
            ui.add_space(3.0);
        }
        ui.add_space(8.0);
        ui.horizontal(|ui| {
            ui.add_space(label_w + gap);
            ui.spacing_mut().item_spacing.x = 6.0;
            for (fill, text) in [(Some(FG.gamma_multiply(0.8)), "fine"), (Some(SIGNAL), "needs attention"), (None, "muted")] {
                let (rect, _) = ui.allocate_exact_size(Vec2::splat(9.0), Sense::hover());
                match fill {
                    Some(f) => {
                        ui.painter().rect_filled(rect, CornerRadius::same(1), f);
                    }
                    None => {
                        ui.painter().rect_stroke(rect.shrink(0.5), CornerRadius::same(1), Stroke::new(1.0, FAINT), egui::StrokeKind::Inside);
                    }
                }
                ui.label(RichText::new(text).font(sans(12.0)).color(DIM));
                ui.add_space(10.0);
            }
        });
        clicked
    }

    fn checks_page(&mut self, ui: &mut egui::Ui) {
        let Ok(cfg) = self.cfg.clone() else {
            ui.label("Fix checks.toml in Settings, then reload.");
            return;
        };
        let busy = self.actions.iter().any(|a| a.after == After::Recheck) || self.running.is_some();
        let mut mute_toggle: Option<(String, bool, String)> = None;
        let mut want_fix: Option<Pending> = None;

        let problems: Vec<&Check> = cfg
            .checks
            .iter()
            .filter(|c| !self.st.is_muted(&c.id) && self.st.result(&c.id).is_some_and(|r| r.status != Status::Ok))
            .collect();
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
                        if ui.add_enabled(!busy, flat_button("Fix all…", true)).on_hover_text(&plan.summary).clicked() {
                            want_fix = Some(Pending { id: "fix-all".into(), name: "Fix all".into(), kind: "FIX", plan, wait_minutes: 15, after: After::Recheck, ask_restore_point: false });
                        }
                    });
                }
            });
            for c in problems {
                let r = self.st.result(&c.id).unwrap();
                ui.horizontal(|ui| {
                    ui.vertical(|ui| {
                        ui.label(RichText::new(&c.name).color(SIGNAL));
                        ui.add(egui::Label::new(RichText::new(&r.detail).color(FG)).wrap());
                        let mut sub = format!("since {}", r.since.format("%d %b %H:%M"));
                        if !c.note.is_empty() {
                            sub = format!("{sub}  ·  {}", c.note);
                        }
                        ui.add(egui::Label::new(RichText::new(sub).color(DIM).size(12.5)).wrap());
                    });
                    ui.with_layout(Layout::right_to_left(Align::Min), |ui| {
                        if icon_button(ui, icon::MUTE, "Mute notifications").clicked() {
                            mute_toggle = Some((c.id.clone(), true, c.name.clone()));
                        }
                        if r.status == Status::Changed {
                            if let Some(plan) = fix::plan(c, r) {
                                if ui.add_enabled(!busy, flat_button("Fix…", true)).on_hover_text(&plan.summary).clicked() {
                                    want_fix = Some(Pending {
                                        id: c.id.clone(),
                                        name: c.name.clone(),
                                        kind: "FIX",
                                        plan,
                                        wait_minutes: 10,
                                        after: After::Recheck,
                                        ask_restore_point: false,
                                    });
                                }
                            }
                        }
                    });
                });
                ui.add_space(10.0);
            }
            ui.add_space(8.0);
        }

        filter_box(ui, &mut self.search, "Filter checks…");
        separator(ui);

        let q = self.search.to_lowercase();
        let mut groups: Vec<&str> = vec![];
        for c in &cfg.checks {
            if !groups.contains(&c.group.as_str()) {
                groups.push(&c.group);
            }
        }
        for g in groups {
            let items: Vec<&Check> = cfg
                .checks
                .iter()
                .filter(|c| c.group == g)
                .filter(|c| q.is_empty() || c.name.to_lowercase().contains(&q) || c.kind.describe().to_lowercase().contains(&q))
                .collect();
            if items.is_empty() {
                continue;
            }
            ui.add_space(10.0);
            let fine = items.iter().all(|c| !self.st.is_muted(&c.id) && self.st.result(&c.id).is_some_and(|r| r.status == Status::Ok));
            let open = !fine || !q.is_empty() || self.open_groups.contains(g);
            let w = ui.available_width();
            if fine && q.is_empty() {
                let (rect, resp) = ui.allocate_exact_size(Vec2::new(w, ROW_H), Sense::click());
                if resp.hovered() {
                    ui.painter().rect_filled(rect, CornerRadius::ZERO, HOVER);
                    ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
                }
                let mut row = ui.new_child(UiBuilder::new().max_rect(rect).layout(Layout::left_to_right(Align::Center)));
                row.add_space(4.0);
                row.label(RichText::new(if open { icon::DOWN } else { icon::RIGHT }.to_string()).font(icon_font(10.0)).color(if resp.hovered() { ACCENT } else { FAINT }));
                row.add_space(4.0);
                row.label(RichText::new(g.to_uppercase()).font(semibold(11.0)).color(DIM).extra_letter_spacing(1.4));
                row.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    ui.add_space(6.0);
                    ui.label(RichText::new(format!("{} fine", items.len())).font(sans(12.5)).color(DIM));
                });
                if resp.clicked() {
                    if open {
                        self.open_groups.remove(g);
                    } else {
                        self.open_groups.insert(g.to_string());
                    }
                }
                if !open {
                    continue;
                }
            } else {
                group_heading(ui, g);
                hline(ui);
                ui.add_space(2.0);
            }
            for c in items {
                let res = self.st.result(&c.id);
                let muted = self.st.is_muted(&c.id);
                let (status, status_col) = match (muted, res.map(|r| r.status)) {
                    (true, _) => ("muted", DIM),
                    (_, None) => ("pending", FAINT),
                    (_, Some(Status::Ok)) => ("ok", DIM),
                    (_, Some(Status::Changed)) => ("changed", SIGNAL),
                    (_, Some(Status::CantCheck)) => ("can't check", SIGNAL),
                };
                let (rect, resp) = ui.allocate_exact_size(Vec2::new(w, ROW_H), Sense::hover());
                // Not resp.hovered(): that turns false over the Mute button itself, which then disappears mid-click.
                let hovered = ui.rect_contains_pointer(rect);
                if hovered {
                    ui.painter().rect_filled(rect, CornerRadius::ZERO, HOVER);
                }
                // A child UI drawn into the row's already-reserved rect, so the row isn't laid out twice.
                let mut row = ui.new_child(UiBuilder::new().max_rect(rect).layout(Layout::left_to_right(Align::Center)));
                let name_w = (w * 0.42).max(200.0);
                let detail_w = (w - name_w - 190.0).max(80.0);
                fixed(&mut row, name_w, |ui| {
                    ui.add(egui::Label::new(RichText::new(&c.name).color(if muted { DIM } else { FG })).truncate());
                });
                fixed(&mut row, detail_w, |ui| {
                    let detail = res.map(|r| r.detail.as_str()).filter(|d| *d != "as expected").unwrap_or("");
                    ui.add(egui::Label::new(RichText::new(detail).color(DIM)).truncate());
                });
                row.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    ui.add_space(6.0);
                    ui.label(RichText::new(status).font(sans(12.0)).color(status_col));
                    if hovered || muted {
                        ui.add_space(8.0);
                        if icon_button(ui, if muted { icon::UNMUTE } else { icon::MUTE }, if muted { "Unmute" } else { "Mute notifications" }).clicked() {
                            mute_toggle = Some((c.id.clone(), !muted, c.name.clone()));
                        }
                    }
                });
                let mut tip = c.kind.describe();
                if !c.note.is_empty() {
                    tip = format!("{tip}\n\n{}", c.note);
                }
                resp.on_hover_text(tip);
            }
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
        let now = chrono::Local::now();
        let mut want: Option<Pending> = None;
        let script = |id: &str, name: &str, script: String, admin: bool, wait: u32| Pending {
            id: id.into(),
            name: name.into(),
            kind: "MAINT",
            plan: fix::Plan { summary: String::new(), action: fix::Action::Script { script, admin } },
            wait_minutes: wait,
            after: After::RefreshMaint,
            ask_restore_point: false,
        };

        ui.horizontal(|ui| {
            group_heading(ui, "Defender");
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if self.info_job.is_some() {
                    ui.label(RichText::new("reading…").color(DIM));
                } else if icon_button(ui, icon::REFRESH, "Refresh").clicked() {
                    self.refresh_info(&ctx);
                }
            });
        });
        hline(ui);
        ui.add_space(6.0);
        match &self.info {
            None => {
                ui.label(RichText::new("reading…").color(DIM));
            }
            Some(Err(e)) => {
                ui.label(RichText::new(e).color(SIGNAL));
            }
            Some(Ok(info)) => match (&info.defender, &info.defender_error) {
                (Some(d), _) => {
                    let age = |t: &Option<chrono::DateTime<chrono::Local>>| t.map(|t| ago(now, t)).unwrap_or_else(|| "never".into());
                    let sig_old = d.sig_updated.is_none_or(|t| (now - t).num_days() >= 3);
                    ui.vertical(|ui| {
                        kv(ui, "Real-time protection", if d.rtp { "on" } else { "off" }, !d.rtp);
                        kv(ui, "Virus definitions", &format!("{}  ·  updated {}", d.sig_version, age(&d.sig_updated)), sig_old);
                        kv(ui, "Last quick scan", &age(&d.quick), false);
                        kv(ui, "Last full scan", &age(&d.full), false);
                        kv(ui, "Detections in history", &d.detections.to_string(), false);
                    });
                }
                (None, e) => {
                    ui.label(RichText::new(format!("Can't read Defender: {}", e.as_deref().unwrap_or("unknown error"))).color(SIGNAL));
                }
            },
        }
        ui.add_space(8.0);
        ui.horizontal(|ui| {
            for (id, label, glyph, s, wait) in [
                ("scan-quick", "Quick scan", icon::SEARCH, maint::quick_scan_script(), 60),
                ("scan-full", "Full scan", icon::SHIELD, maint::full_scan_script(), 600),
                ("defs", "Update definitions", icon::DOWNLOAD, maint::definitions_script(), 30),
            ] {
                if self.is_running(id) {
                    ui.label(RichText::new(format!("{}…", label.to_lowercase())).font(sans(12.5)).color(ACCENT));
                } else if ui.add(flat_button(label, false).icon(glyph)).clicked() {
                    want = Some(script(id, label, s, false, wait));
                }
                ui.add_space(4.0);
            }
        });
        ui.label(RichText::new("Scans run as you and keep going if this window is closed. A full scan takes a while and slows the PC a little.").color(DIM).size(12.5));

        ui.add_space(22.0);
        ui.horizontal(|ui| {
            group_heading(ui, "Windows Update");
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if icon_button(ui, icon::EXTERNAL, "Open Windows Update").clicked() {
                    let _ = std::process::Command::new("explorer.exe").arg("ms-settings:windowsupdate").spawn();
                }
            });
        });
        hline(ui);
        ui.add_space(6.0);
        let p = maint::pause();
        ui.vertical(|ui| {
            let paused = match (p.active(), p.end) {
                (true, Some(end)) => {
                    let left = (end - now).num_days();
                    let started = p.start.map(|s| format!(", paused since {}", s.format("%d %b"))).unwrap_or_default();
                    (format!("paused until {} ({left} days left{started})", end.format("%d %b %Y")), left <= 3)
                }
                _ => ("not paused".to_string(), false),
            };
            kv(ui, "Updates", &paused.0, paused.1);
            kv(ui, "Installing", &maint::install_mode(), false);
        });
        if let Some(Ok(n)) = &self.hardware {
            section_heading(ui, "Hardware");
            ui.vertical(|ui| {
                kv(ui, "Hardware errors, last 30 days", &n.to_string(), false);
            });
            ui.label(RichText::new("Logged by Windows (Event Viewer > System, source WHEA-Logger). New ones also show up in Findings.").color(DIM).size(12.5));
        }

        section_heading(ui, "Gaming");
        for g in maint::gaming() {
            ui.horizontal(|ui| {
                fixed(ui, LABEL_W, |ui| {
                    ui.label(RichText::new(g.name).color(DIM));
                });
                fixed(ui, 70.0, |ui| {
                    ui.label(RichText::new(match g.on {
                        Some(true) => "on",
                        Some(false) => "off",
                        None => "not set",
                    }).font(sans(13.0)));
                });
                if icon_button(ui, icon::EXTERNAL, "Open in Settings").clicked() {
                    let _ = std::process::Command::new("explorer.exe").arg(g.page).spawn();
                }
            });
        }
        ui.label(RichText::new("Checks keep HAGS on and Game Bar recording off; turning HAGS on or off needs a restart.").color(DIM).size(12.5));

        ui.add_space(22.0);
        let driver_count = self.drivers.as_ref().map(|d| d.len()).unwrap_or(0);
        ui.horizontal(|ui| {
            group_heading(ui, "Drivers (not from Microsoft)");
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if driver_count > 0 && text_button(ui, &if self.show_all_drivers { "show main hardware only".to_string() } else { format!("show all {driver_count}") }).clicked() {
                    self.show_all_drivers = !self.show_all_drivers;
                }
            });
        });
        hline(ui);
        ui.add_space(4.0);
        match &self.drivers {
            Some(list) if list.is_empty() => {
                ui.label(RichText::new("Can't read the driver list.").color(SIGNAL));
            }
            Some(list) => {
                {
                    let mut list: Vec<&maint::Driver> = list.iter().filter(|d| self.show_all_drivers || driver_kind(&d.class).1).collect();
                    list.sort_by_key(|d| (driver_kind(&d.class).0, d.name.clone()));
                    let w = ui.available_width();
                    let (class_w, provider_w, version_w, date_w) = (150.0, 190.0, 130.0, 110.0);
                    let name_w = (w - class_w - provider_w - version_w - date_w - 4.0 * ui.spacing().item_spacing.x).max(160.0);
                    for d in list {
                        let (rect, resp) = ui.allocate_exact_size(Vec2::new(w, ROW_H), Sense::hover());
                        if resp.hovered() {
                            ui.painter().rect_filled(rect, CornerRadius::ZERO, HOVER);
                        }
                        let mut row = ui.new_child(UiBuilder::new().max_rect(rect).layout(Layout::left_to_right(Align::Center)));
                        fixed(&mut row, class_w, |ui| {
                            ui.add(egui::Label::new(RichText::new(driver_kind(&d.class).0).color(DIM)).truncate());
                        });
                        fixed(&mut row, name_w, |ui| {
                            ui.add(egui::Label::new(RichText::new(&d.name).color(FG)).truncate());
                        });
                        fixed(&mut row, provider_w, |ui| {
                            ui.add(egui::Label::new(RichText::new(&d.provider).color(DIM)).truncate());
                        });
                        fixed(&mut row, version_w, |ui| {
                            ui.label(RichText::new(&d.version).font(sans(12.5)).color(FG));
                        });
                        fixed(&mut row, date_w, |ui| {
                            ui.label(RichText::new(d.date.clone().unwrap_or_default()).font(sans(12.5)).color(DIM));
                        });
                        resp.on_hover_text(format!("{}\n{}  ·  {}", d.name, d.provider, d.version));
                    }
                }
            }
            None => {
                ui.label(RichText::new("reading…").color(DIM));
            }
        }

        if want.is_some() {
            self.pending = want;
        }
    }

    fn optimize_page(&mut self, ui: &mut egui::Ui) {
        if !self.opt_refreshed {
            self.refresh_optimize();
        }
        let mut want: Option<Pending> = None;
        let busy = self.actions.iter().any(|a| a.after == After::RefreshOptimize);
        let w = ui.available_width();
        let cfg_snap = self.cfg.as_ref().ok().cloned();
        let total_mb = self.mem_info.as_ref().map(|m| m.total_mb);
        let logical_cpus = std::thread::available_parallelism().ok().map(|n| n.get());
        ui.add(egui::Label::new(RichText::new(format!(
            "System profile  ·  RAM: {}  ·  Logical CPUs: {}",
            total_mb.map(|m| format!("{:.1} GB", m as f64 / 1024.0)).unwrap_or_else(|| "unavailable".into()),
            logical_cpus.map(|n| n.to_string()).unwrap_or_else(|| "unavailable".into())
        )).font(sans(13.0)).color(FG)).wrap());
        ui.add(egui::Label::new(RichText::new("Suggestions are filtered where a RAM requirement is known. Applied means the current setting matches its target.").font(sans(12.0)).color(DIM)).wrap());
        ui.add_space(10.0);

        let total_tweaks = optimize::TWEAKS.len();
        let applied_total = optimize::TWEAKS
            .iter()
            .filter(|t| self.tweak_states.get(t.id).copied() == Some(optimize::TweakState::Applied))
            .count();

        // Top 3-column Swiss KPI strip: Live Memory | Active Power Plan | Tuning Coverage.
        let col_w = w / 3.0;
        let strip_h = 118.0;
        let (strip, _) = ui.allocate_exact_size(Vec2::new(w, strip_h), Sense::hover());
        let p = ui.painter();
        p.line_segment([strip.left_top(), strip.right_top()], Stroke::new(1.0, LINE));
        p.line_segment([strip.left_bottom(), strip.right_bottom()], Stroke::new(1.0, LINE));
        for i in 1..3 {
            let x = strip.left() + col_w * i as f32;
            p.line_segment([egui::pos2(x, strip.top()), egui::pos2(x, strip.bottom())], Stroke::new(1.0, LINE));
        }

        // Col 1: Live Memory
        {
            let r = egui::Rect::from_min_size(strip.min, Vec2::new(col_w, strip_h)).shrink2(Vec2::new(0.0, 12.0));
            let mut c = ui.new_child(UiBuilder::new().max_rect(r).layout(Layout::top_down(Align::Min)));
            c.set_width(col_w - 18.0);
            if let Some(m) = &self.mem_info {
                let bad = m.load_pct >= 88;
                let col = if bad { SIGNAL } else { FG };
                c.horizontal(|ui| {
                    ui.label(RichText::new(format!("{}%", m.load_pct)).font(semibold(32.0)).color(col));
                    ui.add_space(6.0);
                    ui.vertical(|ui| {
                        ui.add_space(4.0);
                        ui.label(RichText::new("MEMORY").font(semibold(10.0)).color(DIM).extra_letter_spacing(1.2));
                        ui.label(RichText::new(format!("{:.1} / {:.1} GB used", m.used_mb() as f32 / 1024.0, m.total_mb as f32 / 1024.0)).font(sans(12.0)).color(DIM));
                    });
                });
                let (bar, _) = c.allocate_exact_size(Vec2::new((col_w - 26.0).max(100.0), 2.0), Sense::hover());
                c.painter().rect_filled(bar, CornerRadius::ZERO, LINE);
                c.painter().rect_filled(egui::Rect::from_min_size(bar.min, Vec2::new(bar.width() * (m.load_pct as f32 / 100.0).clamp(0.0, 1.0), 2.0)), CornerRadius::ZERO, col);
                c.add_space(8.0);
                c.horizontal(|ui| {
                    ui.label(RichText::new(format!("{:.1} GB free", m.avail_mb as f32 / 1024.0)).font(sans(11.5)).color(DIM));
                    ui.add_space(10.0);
                    if !busy && text_button(ui, "Trim RAM cache…").on_hover_text("Manual only — empties idle working sets & purges standby list (admin).").clicked() {
                        want = Some(Pending {
                            id: "opt-trim-ram".into(),
                            name: "Trim RAM cache".into(),
                            kind: "MAINT",
                            plan: fix::Plan {
                                summary: "Empties idle process working sets and purges the NTFS standby list (admin). Best on 4–8 GB PCs under heavy RAM pressure; on 16+ GB PCs Windows refills cached pages from disk afterwards.".into(),
                                action: fix::Action::Script { script: optimize::trim_memory_script(), admin: true },
                            },
                            wait_minutes: 5,
                            after: After::RefreshOptimize,
                            ask_restore_point: false,
                        });
                    }
                });
            } else {
                c.label(RichText::new("Memory unavailable").color(DIM));
            }
        }

        // Col 2: Power Plan
        {
            let r = egui::Rect::from_min_size(strip.min + Vec2::new(col_w + 18.0, 0.0), Vec2::new(col_w - 18.0, strip_h)).shrink2(Vec2::new(0.0, 12.0));
            let mut c = ui.new_child(UiBuilder::new().max_rect(r).layout(Layout::top_down(Align::Min)));
            c.label(RichText::new("POWER PLAN").font(semibold(10.0)).color(DIM).extra_letter_spacing(1.2));
            c.add_space(4.0);
            let ps_name = self.power_scheme.clone().unwrap_or_else(|| "Unknown".into());
            let is_high = ps_name.to_lowercase().contains("high") || ps_name.to_lowercase().contains("ultimate");
            c.add(egui::Label::new(RichText::new(&ps_name).font(semibold(22.0)).color(FG)).truncate());
            c.add_space(2.0);
            c.label(RichText::new(if is_high { "Higher clocks & fan/battery use" } else { "Standard adaptive CPU scaling" }).font(sans(12.0)).color(DIM));
            c.add_space(10.0);
            let toggle_label = if is_high { "Switch to Balanced…" } else { "Switch to High Perf…" };
            if !busy && text_button(ui, toggle_label).clicked() {
                if let Some(t) = optimize::TWEAKS.iter().find(|t| t.id == "power-high-perf") {
                    want = Some(Pending {
                        id: "opt-power-toggle".into(),
                        name: if is_high { "Switch power plan to Balanced".into() } else { "Switch power plan to High Performance".into() },
                        kind: "MAINT",
                        plan: optimize::tweak_plan(t, !is_high),
                        wait_minutes: 2,
                        after: After::RefreshOptimize,
                        ask_restore_point: false,
                    });
                }
            }
        }

        // Col 3: Tuning Coverage
        {
            let r = egui::Rect::from_min_size(strip.min + Vec2::new(col_w * 2.0 + 18.0, 0.0), Vec2::new(col_w - 18.0, strip_h)).shrink2(Vec2::new(0.0, 12.0));
            let mut c = ui.new_child(UiBuilder::new().max_rect(r).layout(Layout::top_down(Align::Min)));
            c.horizontal(|ui| {
                ui.label(RichText::new(format!("{applied_total}")).font(semibold(32.0)).color(FG));
                ui.label(RichText::new(format!("/ {total_tweaks}")).font(sans(16.0)).color(DIM));
                ui.add_space(6.0);
                ui.vertical(|ui| {
                    ui.add_space(6.0);
                    ui.label(RichText::new("APPLIED").font(semibold(10.0)).color(DIM).extra_letter_spacing(1.2));
                    ui.label(RichText::new("settings match target values").font(sans(12.0)).color(DIM));
                });
            });
            let (bar, _) = c.allocate_exact_size(Vec2::new((col_w - 28.0).max(100.0), 2.0), Sense::hover());
            c.painter().rect_filled(bar, CornerRadius::ZERO, LINE);
            let frac = if total_tweaks > 0 { applied_total as f32 / total_tweaks as f32 } else { 0.0 };
            c.painter().rect_filled(egui::Rect::from_min_size(bar.min, Vec2::new(bar.width() * frac, 2.0)), CornerRadius::ZERO, FG);
            c.add_space(8.0);
            if !busy && text_button(ui, "Restore Windows defaults…").clicked() {
                want = Some(Pending {
                    id: "opt-restore-all".into(),
                    name: "Restore Windows defaults".into(),
                    kind: "MAINT",
                    plan: optimize::restore_all_plan(),
                    wait_minutes: 10,
                    after: After::RefreshOptimize,
                    ask_restore_point: true,
                });
            }
        }

        // Compact single-row profile bar + filter + refresh.
        ui.add_space(16.0);
        ui.add(egui::Label::new(RichText::new("Applied counts matching settings. It does not measure performance gains.").font(sans(12.0)).color(DIM)).wrap());
        ui.add_space(6.0);
        ui.horizontal(|ui| {
            for (profile, primary) in [(optimize::Profile::Potato, true), (optimize::Profile::Gaming, false), (optimize::Profile::Privacy, false)] {
                let count = optimize::TWEAKS.iter().filter(|t| t.profiles.contains(&profile) && optimize::suitable_for_memory(t, total_mb)).count();
                let label = format!("{}  ({})", profile.name(), count);
                if ui.add_enabled(!busy, flat_button(&label, primary)).on_hover_text(profile.description()).clicked() {
                    want = Some(Pending {
                        id: format!("profile-{}", profile.name().to_lowercase().replace(' ', "-")),
                        name: format!("Apply {} profile", profile.name()),
                        kind: "MAINT",
                        plan: optimize::profile_plan(profile, total_mb),
                        wait_minutes: 10,
                        after: After::RefreshOptimize,
                        ask_restore_point: true,
                    });
                }
                ui.add_space(4.0);
            }
            if ui.add_enabled(!busy, flat_button("Restore point…", false)).on_hover_text("Create a Windows System Restore Point now.").clicked() {
                let desc = format!("argus manual {}", chrono::Local::now().format("%d %b %H:%M"));
                want = Some(Pending {
                    id: "opt-restore-point".into(),
                    name: "Create System Restore Point".into(),
                    kind: "MAINT",
                    plan: fix::Plan {
                        summary: "Enables System Restore if needed and creates a restore point via Checkpoint-Computer (admin). Note: Windows throttles restore points to once per 24 h by default.".into(),
                        action: fix::Action::Script { script: optimize::create_restore_point_script(&desc), admin: true },
                    },
                    wait_minutes: 5,
                    after: After::RefreshOptimize,
                    ask_restore_point: false,
                });
            }
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if icon_button(ui, icon::REFRESH, "Re-read system state").clicked() {
                    self.refresh_optimize();
                }
                ui.add_space(8.0);
                filter_box(ui, &mut self.opt_search, "Filter tweaks…");
            });
        });

        // Collapsible live Top Memory Processes drawer (native Win32).
        ui.add_space(12.0);
        ui.horizontal(|ui| {
            let arrow = if self.show_top_procs { icon::DOWN } else { icon::RIGHT };
            let r = ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 6.0;
                glyph(ui, arrow, 10.0, DIM);
                group_heading(ui, "Top memory processes");
            });
            if r.response.interact(Sense::click()).clicked() {
                self.show_top_procs = !self.show_top_procs;
                if self.show_top_procs {
                    self.top_procs = optimize::top_memory_processes(8);
                }
            }
            if self.show_top_procs {
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    ui.label(RichText::new("live · grouped by app").font(sans(11.5)).color(FAINT));
                });
            }
        });
        hline(ui);
        if self.show_top_procs {
            if self.top_procs.is_empty() {
                self.top_procs = optimize::top_memory_processes(8);
            }
            for proc in self.top_procs.clone() {
                let (rect, _) = ui.allocate_exact_size(Vec2::new(w, 26.0), Sense::hover());
                let hovered = ui.rect_contains_pointer(rect);
                if hovered {
                    ui.painter().rect_filled(rect, CornerRadius::ZERO, HOVER);
                }
                let mut row = ui.new_child(UiBuilder::new().max_rect(rect).layout(Layout::left_to_right(Align::Center)));
                fixed(&mut row, (w - 220.0).max(160.0), |ui| {
                    ui.add(egui::Label::new(RichText::new(&proc.name).font(sans(12.5)).color(FG)).truncate());
                });
                fixed(&mut row, 90.0, |ui| {
                    ui.label(RichText::new(format!("{} MB", proc.working_set_mb)).font(sans(12.0)).color(if proc.working_set_mb >= 1000 { SIGNAL } else { DIM }));
                });
                row.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    if proc.can_end && (hovered || proc.working_set_mb >= 1000) {
                        if text_button(ui, "End task…").clicked() {
                            let base = proc.name.strip_suffix(".exe").unwrap_or(&proc.name);
                            let safe = base.replace('\'', "''");
                            want = Some(Pending {
                                id: format!("kill-{}", proc.pid),
                                name: format!("End {}", proc.name),
                                kind: "MAINT",
                                plan: fix::Plan {
                                    summary: format!("Stops all running instances of {} ({} MB working set). Unsaved work in that app may be lost.", proc.name, proc.working_set_mb),
                                    action: fix::Action::Script {
                                        script: format!("Stop-Process -Name '{safe}' -Force -ErrorAction Stop; Write-Output 'Stopped {}.'", proc.name),
                                        admin: false,
                                    },
                                },
                                wait_minutes: 1,
                                after: After::RefreshOptimize,
                                ask_restore_point: false,
                            });
                        }
                    } else if !proc.can_end {
                        ui.label(RichText::new("system").font(sans(11.0)).color(FAINT));
                    }
                });
            }
        }

        let q = self.opt_search.to_lowercase();
        for cat in optimize::Category::ALL {
            let items: Vec<&optimize::Tweak> = optimize::TWEAKS
                .iter()
                .filter(|t| t.category == *cat)
                .filter(|t| optimize::suitable_for_memory(t, total_mb))
                .filter(|t| q.is_empty() || t.name.to_lowercase().contains(&q) || t.detail.to_lowercase().contains(&q) || t.impact.to_lowercase().contains(&q))
                .collect();
            if items.is_empty() {
                continue;
            }
            let cat_applied = items.iter().filter(|t| self.tweak_states.get(t.id).copied() == Some(optimize::TweakState::Applied)).count();
            let collapsed = q.is_empty() && self.collapsed_opt_cats.contains(cat.title());
            ui.add_space(16.0);
            let (hdr, hdr_resp) = ui.allocate_exact_size(Vec2::new(w, 24.0), Sense::click());
            if hdr_resp.hovered() {
                ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
            }
            let mut hrow = ui.new_child(UiBuilder::new().max_rect(hdr).layout(Layout::left_to_right(Align::Center)));
            glyph(&mut hrow, if collapsed { icon::RIGHT } else { icon::DOWN }, 10.0, if hdr_resp.hovered() { FG } else { DIM });
            hrow.add_space(4.0);
            group_heading(&mut hrow, cat.title());
            hrow.with_layout(Layout::right_to_left(Align::Center), |ui| {
                ui.label(RichText::new(format!("{cat_applied} / {} applied", items.len())).font(sans(12.0)).color(DIM));
            });
            hline(ui);
            if hdr_resp.clicked() && q.is_empty() {
                if collapsed {
                    self.collapsed_opt_cats.remove(cat.title());
                } else {
                    self.collapsed_opt_cats.insert(cat.title());
                }
            }
            if collapsed {
                continue;
            }

            for t in items {
                let st = self.tweak_states.get(t.id).copied().unwrap_or(optimize::TweakState::Unknown);
                let (dot_fill, status_txt, status_col) = match st {
                    optimize::TweakState::Applied => (Some(FG), "applied", FG),
                    optimize::TweakState::Partial => (Some(SIGNAL), "partial", SIGNAL),
                    optimize::TweakState::Default => (None, "default", DIM),
                    optimize::TweakState::Unknown => (None, "—", FAINT),
                };
                let watched = cfg_snap.as_ref().is_some_and(|c| optimize::is_watched(t, c));
                ui.add_space(6.0);
                let resp = ui.horizontal(|ui| {
                    let left_w = (w - 255.0).max(240.0);
                    ui.allocate_ui_with_layout(Vec2::new(left_w, 0.0), Layout::top_down(Align::Min), |ui| {
                        ui.set_width(left_w);
                        ui.horizontal(|ui| {
                            ui.spacing_mut().item_spacing.x = 6.0;
                            let (dot, _) = ui.allocate_exact_size(Vec2::splat(7.0), Sense::hover());
                            match dot_fill {
                                Some(f) => {
                                    ui.painter().rect_filled(dot, CornerRadius::same(1), f);
                                }
                                None => {
                                    ui.painter().rect_stroke(dot, CornerRadius::same(1), Stroke::new(1.0, FAINT), egui::StrokeKind::Inside);
                                }
                            }
                            ui.label(RichText::new(t.name).font(sans(13.5)).color(FG));
                            pill_tag(ui, t.impact, if t.impact == "HIGH RAM" || t.impact == "LOW LATENCY" { FG.gamma_multiply(0.85) } else { DIM });
                            if t.profiles.contains(&optimize::Profile::Potato) {
                                pill_tag(ui, "POTATO", DIM);
                            }
                            if t.admin {
                                pill_tag(ui, "ADMIN", FAINT);
                            }
                            if t.needs_restart {
                                pill_tag(ui, "RESTART", FAINT);
                            }
                        });
                        ui.add_space(1.0);
                        ui.horizontal(|ui| {
                            ui.add_space(13.0);
                            let line = if t.caution.is_empty() {
                                t.detail.to_string()
                            } else {
                                format!("{}  —  {}", t.detail, t.caution)
                            };
                            let col = if t.caution.is_empty() { DIM } else { SIGNAL.gamma_multiply(0.85) };
                            ui.add(egui::Label::new(RichText::new(line).font(sans(12.0)).color(col)).truncate());
                        });
                    });
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        if st == optimize::TweakState::Applied {
                            if ui.add_enabled(!busy, flat_button("Revert…", false).width(74.0)).clicked() {
                                want = Some(Pending {
                                    id: format!("opt-revert-{}", t.id),
                                    name: format!("Revert: {}", t.name),
                                    kind: "MAINT",
                                    plan: optimize::tweak_plan(t, false),
                                    wait_minutes: 5,
                                    after: After::RefreshOptimize,
                                    ask_restore_point: t.drastic,
                                });
                            }
                        } else if ui.add_enabled(!busy, flat_button("Apply…", false).width(74.0)).clicked() {
                            want = Some(Pending {
                                id: format!("opt-apply-{}", t.id),
                                name: format!("Apply: {}", t.name),
                                kind: "MAINT",
                                plan: optimize::tweak_plan(t, true),
                                wait_minutes: 5,
                                after: After::RefreshOptimize,
                                ask_restore_point: t.drastic,
                            });
                        }
                        ui.add_space(10.0);
                        if !t.watch_toml.is_empty() {
                            if watched {
                                ui.label(RichText::new("watching").font(sans(11.5)).color(FAINT));
                            } else if text_button(ui, "Watch").on_hover_text("Add this setting to checks.toml so argus alerts you if Windows reverts it.").clicked() {
                                match optimize::watch_tweak(t) {
                                    Ok(true) => {
                                        self.cfg = config::load();
                                        self.message = Some(format!("Now watching '{}' in Checks.", t.name));
                                    }
                                    Ok(false) => {
                                        self.message = Some(format!("Already watching '{}'.", t.name));
                                    }
                                    Err(e) => {
                                        self.message = Some(format!("Couldn't add watch check: {e}"));
                                    }
                                }
                            }
                            ui.add_space(10.0);
                        }
                        ui.label(RichText::new(status_txt).font(sans(11.5)).color(status_col));
                    });
                });
                let tip = if t.caution.is_empty() { t.detail.to_string() } else { format!("{}\n\nNote: {}", t.detail, t.caution) };
                resp.response.on_hover_text(tip);
                ui.add_space(6.0);
                hline(ui);
            }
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
            ask_restore_point: false,
        };
        let mut ignore: Option<std::path::PathBuf> = None;
        ui.horizontal(|ui| {
            let summary = match &self.leftovers {
                None => "Scanning top-level AppData, ProgramData, Program Files and dot-folders…".to_string(),
                Some(list) if list.is_empty() => "Nothing left behind.".to_string(),
                Some(list) => format!(
                    "{} folders, {} total. Check each before deleting.",
                    list.len(),
                    leftovers::human_size(list.iter().map(|l| l.bytes).sum())
                ),
            };
            fixed(ui, (ui.available_width() - 140.0).max(100.0), |ui| {
                ui.add(egui::Label::new(RichText::new(summary).color(DIM)).truncate());
            });
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if self.leftovers_job.is_some() {
                    ui.label(RichText::new("scanning…").color(DIM));
                } else if ui.add(flat_button(if self.leftovers.is_some() { "Scan again" } else { "Scan" }, false).icon(icon::SEARCH)).clicked() {
                    self.scan_leftovers(&ctx);
                }
            });
        });
        ui.add_space(8.0);
        hline(ui);
        ui.add_space(6.0);
        match &self.leftovers {
            Some(list) if !list.is_empty() => {
                let w = ui.available_width();
                let (size_w, date_w, actions_w) = (90.0, 100.0, 210.0);
                let path_w = (w - size_w - date_w - actions_w - 3.0 * ui.spacing().item_spacing.x).max(200.0);
                for l in list {
                    let (rect, _) = ui.allocate_exact_size(Vec2::new(w, ROW_H), Sense::hover());
                    if ui.rect_contains_pointer(rect) {
                        ui.painter().rect_filled(rect, CornerRadius::ZERO, HOVER);
                    }
                    let mut row = ui.new_child(UiBuilder::new().max_rect(rect).layout(Layout::left_to_right(Align::Center)));
                    let shown = l.path.display().to_string();
                    fixed(&mut row, path_w, |ui| {
                        ui.add(egui::Label::new(RichText::new(&shown).color(FG)).truncate());
                    });
                    fixed(&mut row, size_w, |ui| {
                        ui.label(RichText::new(leftovers::human_size(l.bytes)).font(sans(12.5)).color(FG));
                    });
                    fixed(&mut row, date_w, |ui| {
                        ui.label(RichText::new(l.modified.map(|m| m.format("%d %b %Y").to_string()).unwrap_or_default()).font(sans(12.5)).color(DIM));
                    });
                    let id = format!("leftover-{shown}");
                    row.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        if self.is_running(&id) {
                            ui.label(RichText::new("deleting…").color(DIM));
                            return;
                        }
                        if icon_button(ui, icon::DELETE, "Move to the Recycle Bin…").clicked() {
                            let admin = leftovers::needs_admin(&l.path);
                            let mut p = script(&id, &format!("Delete {shown}"), leftovers::delete_script(&l.path), admin, 30);
                            p.plan.summary = format!("Moves this folder ({}) to the Recycle Bin, so you can restore it if something needed it.", leftovers::human_size(l.bytes));
                            want = Some(p);
                        }
                        if icon_button(ui, icon::HIDE, "Ignore").clicked() {
                            ignore = Some(l.path.clone());
                        }
                        if icon_button(ui, icon::FOLDER, "Open folder").clicked() {
                            let _ = std::process::Command::new("explorer.exe").arg(&l.path).spawn();
                        }
                    });
                }
            }
            _ => {}
        }
        if !self.st.deleted_leftovers.is_empty() {
            separator(ui);
            group_heading(ui, "Recently deleted");
            ui.label(RichText::new("In the Recycle Bin, unless you've emptied it.").color(DIM).size(12.5));
            ui.add_space(4.0);
            for p in self.st.deleted_leftovers.clone() {
                let id = format!("restore-{p}");
                ui.horizontal(|ui| {
                    ui.add(egui::Label::new(RichText::new(&p).color(FG)).truncate());
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        if self.is_running(&id) {
                            ui.label(RichText::new("restoring…").color(DIM));
                        } else if icon_button(ui, icon::UNDO, "Restore").clicked() {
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
                    if text_button(ui, if self.show_ignored { "Hide" } else { "Show" }).clicked() {
                        self.show_ignored = !self.show_ignored;
                    }
                });
            });
        }
        if self.show_ignored && !self.st.ignored_leftovers.is_empty() {
            let mut unignore: Option<String> = None;
            for p in &self.st.ignored_leftovers {
                ui.horizontal(|ui| {
                    ui.add(egui::Label::new(RichText::new(p).color(FG)).truncate());
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        if icon_button(ui, icon::SHOW, "Stop ignoring").clicked() {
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

        if want.is_some() {
            self.pending = want;
        }
    }

    fn findings_page(&mut self, ui: &mut egui::Ui) {
        let active_count = self.st.findings.iter().filter(|f| !f.dismissed).count();
        ui.horizontal(|ui| {
            let summary = if active_count == 0 {
                "No new findings.".to_string()
            } else {
                format!("{active_count} new finding{}.", if active_count == 1 { "" } else { "s" })
            };
            ui.label(RichText::new(summary).font(sans(13.0)).color(if active_count > 0 { FG } else { DIM }));
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if text_button(ui, "Dismiss all").clicked() {
                    let _ = state::update(|s| s.findings.iter_mut().for_each(|f| f.dismissed = true));
                    self.reload_state();
                }
                ui.add_space(16.0);
                if text_button(ui, if self.show_dismissed { "Hide dismissed" } else { "Show dismissed" }).clicked() {
                    self.show_dismissed = !self.show_dismissed;
                }
            });
        });
        ui.add_space(8.0);
        hline(ui);
        ui.add_space(10.0);
        let mut dismiss: Option<usize> = None;
        let mut any = false;
        let (time_w, action_w) = (110.0, 80.0);
        let text_w = (ui.available_width() - time_w - action_w - 2.0 * ui.spacing().item_spacing.x).max(200.0);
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
                    ui.label(RichText::new(f.time.format("%d %b %H:%M").to_string()).font(sans(12.5)).color(DIM));
                });
                fixed_top(ui, text_w, |ui| {
                    ui.vertical(|ui| {
                        ui.add(egui::Label::new(RichText::new(&head).color(if f.dismissed { DIM } else { FG })).wrap());
                        if !detail.is_empty() {
                            ui.add(egui::Label::new(RichText::new(&detail).color(DIM).size(12.5)).wrap());
                        }
                    });
                });
                fixed_top(ui, action_w, |ui| {
                    ui.with_layout(Layout::right_to_left(Align::Min), |ui| {
                        if !f.dismissed && icon_button(ui, icon::CLOSE, "Dismiss").clicked() {
                            dismiss = Some(i);
                        }
                    });
                });
            });
            ui.add_space(10.0);
        }
        if !any {
            ui.label(RichText::new("Nothing new.").color(DIM));
        }
        if let Some(i) = dismiss {
            let target = self.st.findings[i].clone();
            let _ = state::update(|s| {
                if let Some(f) = s.findings.iter_mut().find(|f| f.time == target.time && f.text == target.text) {
                    f.dismissed = true;
                }
            });
            self.reload_state();
        }
    }

    fn log_page(&mut self, ui: &mut egui::Ui) {
        ui.horizontal(|ui| {
            if let Some(f) = segmented(
                ui,
                &[
                    ("Important", LogFilter::Important),
                    ("All", LogFilter::All),
                    ("Problems", LogFilter::Problems),
                    ("New", LogFilter::New),
                    ("Actions", LogFilter::Actions),
                ],
                Some(self.log_filter),
            ) {
                self.log_filter = f;
            }
            ui.add_space(14.0);
            filter_box(ui, &mut self.log_search, "Filter log…");
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if icon_button(ui, icon::DOC, "Open the log file").clicked() {
                    let _ = std::process::Command::new("notepad.exe").arg(config::log_file()).spawn();
                }
            });
        });
        ui.add_space(8.0);
        hline(ui);
        ui.add_space(6.0);
        let search = self.log_search.to_lowercase();
        egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
            // Log lines are "yyyy-MM-dd HH:mm  KIND       text", so the kind sits at a fixed column.
            let prefix_w = 230.0;
            let text_w = (ui.available_width() - prefix_w - ui.spacing().item_spacing.x).max(200.0);
            let mut shown: Vec<(&String, usize)> = vec![];
            for l in self.log_lines.iter().rev() {
                let kind = l.get(18..29).unwrap_or("").trim();
                let problem = matches!(kind, "CHANGED" | "CANTCHECK" | "ERROR");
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
                let kind = l.get(18..29).unwrap_or("").trim();
                let problem = matches!(kind, "CHANGED" | "CANTCHECK" | "ERROR");
                let color = if problem { SIGNAL } else if matches!(kind, "OK" | "INFO") { DIM } else { FG };
                let (prefix, text) = if l.len() > 29 && l.is_char_boundary(29) { l.split_at(29) } else { (l.as_str(), "") };
                let text = if n > 1 { format!("{text}  ×{n}") } else { text.to_string() };
                ui.horizontal_top(|ui| {
                    fixed_top(ui, prefix_w, |ui| {
                        ui.label(RichText::new(prefix.trim_end()).monospace().color(if problem { SIGNAL } else { DIM }));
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
        let now = chrono::Local::now();

        group_heading(ui, "Checks");
        ui.add_space(4.0);
        hline(ui);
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
        setting_row(ui, "Your checks", &format!("checks.toml in {data}. Reload after editing it."), |ui| {
            if icon_button(ui, icon::FOLDER, "Open folder").clicked() {
                let _ = std::process::Command::new("explorer.exe").arg(config::data_dir()).spawn();
            }
            if icon_button(ui, icon::REFRESH, "Reload").clicked() {
                reload = true;
            }
            if icon_button(ui, icon::EDIT, "Edit in Notepad").clicked() {
                let _ = std::process::Command::new("notepad.exe").arg(config::checks_file()).spawn();
            }
        });
        if reload {
            self.cfg = config::load();
            self.message = Some(match &self.cfg {
                Ok(c) => format!("Loaded {} checks.", c.checks.len()),
                Err(e) => e.clone(),
            });
        }
        for category in ["Built-in", "Custom"] {
            let presets: Vec<&'static config::Preset> = config::PRESETS.iter().filter(|p| p.category == category).collect();
            if presets.is_empty() {
                continue;
            }
            let title = if category == "Custom" { "Custom presets" } else { "Check presets" };
            let desc = if category == "Custom" {
                "Saved profiles you can switch to anytime. Your current checks.toml is backed up to checks.toml.bak."
            } else {
                "Safe starter checks for any Windows PC. Switching backs up your current checks.toml first."
            };
            setting_row(ui, title, desc, |ui| {
                for preset in presets.iter().rev() {
                    if ui.add(flat_button(preset.name, false)).on_hover_text(preset.description).clicked() {
                        self.pending_preset = Some(preset);
                    }
                }
            });
        }

        settings_section(ui, "Gaming");
        setting_row(ui, "Postpone checks during games", "Waits while a full-screen game runs, so nothing can cause a hitch.", |ui| {
            changed |= toggle(ui, &mut s.defer_while_gaming);
        });
        setting_row(ui, "Game warnings", "A sound and a notification when a game starts on battery or with a VPN connected.", |ui| {
            changed |= toggle(ui, &mut s.game_warnings);
        });
        setting_row(ui, "VPN adapter words", "Looked for in network adapter names, comma-separated.", |ui| {
            changed |= ui.add(egui::TextEdit::singleline(&mut s.vpn_words).desired_width(200.0)).changed();
        });

        settings_section(ui, "Keep awake");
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
        setting_row(ui, "Keep the PC awake", &status, |ui| {
            if let Some(v) = segmented(ui, &[("Off", -1i64), ("On", 0), ("30 min", 30), ("1 h", 60), ("2 h", 120), ("4 h", 240)], current) {
                s.awake = v >= 0;
                s.awake_until = (v > 0).then(|| now + chrono::Duration::minutes(v));
                s.awake_minutes = v.max(0) as u32;
                changed = true;
            }
        });
        setting_row(ui, "Keep the screen on too", "Only while the PC is kept awake.", |ui| {
            changed |= toggle(ui, &mut s.awake_screen);
        });

        settings_section(ui, "Notifications");
        setting_row(ui, "Notifications", "New problems and findings, a daily reminder while something stays wrong, and a monthly still-running notice.", |ui| {
            changed |= toggle(ui, &mut s.notifications);
        });

        settings_section(ui, "Keyboard");
        setting_row(ui, "Copilot key as Right Ctrl", "Holds Right Ctrl while the Copilot key is down.", |ui| {
            changed |= toggle(ui, &mut s.remap_copilot);
        });

        settings_section(ui, "Startup");
        let mut startup = self.startup_enabled;
        setting_row(ui, "Start with Windows", "Runs the tray app when you sign in, so checks happen on their own.", |ui| {
            if toggle(ui, &mut startup) {
                if let Err(e) = set_startup_entry(startup) {
                    self.message = Some(e);
                }
                self.startup_enabled = startup_entry_enabled();
            }
        });
        if !state::SingleInstance::is_running(tray::TRAY_MUTEX) {
            setting_row(ui, "The tray app isn't running", "Automatic checks are off until it starts.", |ui| {
                if ui.add(flat_button("Start it", false).icon(icon::PLAY)).clicked() {
                    if let Ok(exe) = std::env::current_exe() {
                        let _ = std::process::Command::new(exe).spawn();
                    }
                }
            });
        }

        if changed {
            let s2 = s.clone();
            let _ = state::update(|st| st.settings = s2);
            self.st.settings = s;
            self.st_mtime = state::modified_time();
        }

        settings_section(ui, "Updates");
        let mut want: Option<Pending> = None;
        let update_note = match (&self.update_job, &self.update) {
            (Some(_), _) => "Checking…".to_string(),
            (_, Some(Ok(Some(r)))) => format!("Version {} is available.", r.version),
            (_, Some(Ok(None))) => "Up to date.".to_string(),
            (_, Some(Err(e))) => format!("Couldn't check: {e}"),
            _ => "Only releases tagged vX.Y.Z count, and nothing installs until you click Update.".to_string(),
        };
        setting_row(ui, &format!("argus v{}{}", update::CURRENT, update::BUILD), &update_note, |ui| {
            if self.update_job.is_none() && ui.add(flat_button("Check for updates", false).icon(icon::SYNC)).clicked() {
                let ctx = ui.ctx().clone();
                self.update_job = Some(spawn_job(&ctx, update::check));
            }
            if let Some(Ok(Some(r))) = &self.update {
                ui.add_space(10.0);
                if self.is_running("update") {
                    ui.label(RichText::new("updating…").color(DIM));
                } else if ui.add(flat_button("Update…", true).icon(icon::DOWNLOAD)).clicked() {
                    if let Some(script) = update::install_script(r) {
                        want = Some(Pending {
                            id: "update".into(),
                            name: format!("Update argus to v{}", r.version),
                            kind: "MAINT",
                            plan: fix::Plan {
                                summary: "Downloads the release from GitHub, checks it against its published SHA-256, swaps the exe and restarts argus. Settings, checks and the log are kept.".into(),
                                action: fix::Action::Script { script, admin: false },
                            },
                            wait_minutes: 5,
                            after: After::RefreshMaint,
                            ask_restore_point: false,
                        });
                    }
                }
                ui.add_space(4.0);
                if icon_button(ui, icon::DOC, "Release notes").clicked() {
                    let _ = std::process::Command::new("explorer.exe").arg(&r.page).spawn();
                }
            }
        });
        if want.is_some() {
            self.pending = want;
        }

        ui.add_space(26.0);
        ui.horizontal(|ui| {
            group_heading(ui, "Credits & licences");
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if text_button(ui, if self.show_credits { "Hide" } else { "Show" }).clicked() {
                    self.show_credits = !self.show_credits;
                }
            });
        });
        ui.add_space(4.0);
        hline(ui);
        ui.add_space(8.0);
        if !self.show_credits {
            ui.label(RichText::new("argus is under the Apache License 2.0. It uses the IBM Plex typeface and about 160 open-source Rust libraries.").color(DIM).size(12.5));
            return;
        }
        ui.label(RichText::new("argus: Apache License 2.0.").color(FG));
        ui.label(RichText::new("Typeface: IBM Plex Sans and IBM Plex Mono, © 2017 IBM Corp., SIL Open Font License 1.1.").color(FG));
        ui.horizontal(|ui| {
            if text_button(ui, if self.show_font_license { "Hide font licence" } else { "Show font licence" }).clicked() {
                self.show_font_license = !self.show_font_license;
            }
        });
        if self.show_font_license {
            egui::Frame::new().stroke(Stroke::new(1.0, LINE)).inner_margin(Margin::same(10)).show(ui, |ui| {
                egui::ScrollArea::vertical().max_height(220.0).show(ui, |ui| {
                    ui.add(egui::Label::new(RichText::new(FONT_LICENSE).monospace().color(DIM).size(12.0)).wrap());
                });
            });
        }
        ui.add_space(10.0);
        ui.label(RichText::new("Built with these Rust libraries:").color(FG));
        egui::Grid::new("credits").num_columns(2).spacing([24.0, 4.0]).show(ui, |ui| {
            for (name, what, license) in CREDITS {
                ui.label(RichText::new(*name).color(FG));
                ui.label(RichText::new(format!("{what}  ·  {license}")).color(DIM));
                ui.end_row();
            }
        });
        ui.add_space(4.0);
        ui.add(
            egui::Label::new(
                RichText::new("These pull in about 150 smaller libraries, all under permissive licences (MIT, Apache-2.0, BSD, ISC, Zlib, Unicode, Unlicense). Run cargo tree in the source folder for the full list.")
                    .color(DIM)
                    .size(12.5),
            )
            .wrap(),
        );
    }

    fn preset_confirm_dialog(&mut self, ctx: &egui::Context) {
        let Some(preset) = self.pending_preset else { return };
        let mut close = false;
        let mut apply = false;
        let frame = egui::Frame::new().fill(PANEL).stroke(Stroke::new(1.0, LINE)).corner_radius(CornerRadius::same(4)).inner_margin(Margin::same(26));
        egui::Modal::new(egui::Id::unique("preset-modal")).frame(frame).backdrop_color(Color32::from_black_alpha(200)).show(ctx, |ui| {
            ui.set_width(520.0);
            ui.label(RichText::new(format!("Apply {}?", preset.name)).font(semibold(16.0)).color(FG));
            ui.add_space(6.0);
            ui.add(egui::Label::new(RichText::new(preset.description).color(DIM)).wrap());
            ui.add_space(10.0);
            ui.add(
                egui::Label::new(
                    RichText::new(format!(
                        "This replaces {} with the '{}' ({}) preset. Your current file will be saved to checks.toml.bak.",
                        config::checks_file().display(),
                        preset.name,
                        preset.category
                    ))
                    .color(DIM)
                    .size(12.5),
                )
                .wrap(),
            );
            ui.add_space(18.0);
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if ui.add(flat_button("Apply preset", true)).clicked() {
                    apply = true;
                }
                ui.add_space(8.0);
                if ui.add(flat_button("Cancel", false)).clicked() {
                    close = true;
                }
            });
        });
        if apply {
            match config::apply_preset(preset.id) {
                Ok(cfg) => {
                    state::log("INFO", format!("Applied check preset '{}' ({} checks)", preset.name, cfg.checks.len()));
                    self.message = Some(format!("Applied {} ({} checks). Previous file saved as checks.toml.bak.", preset.name, cfg.checks.len()));
                    self.cfg = Ok(cfg);
                }
                Err(e) => {
                    self.message = Some(format!("Couldn't apply preset: {e}"));
                }
            }
            self.pending_preset = None;
        } else if close {
            self.pending_preset = None;
        }
    }

    fn confirm_dialog(&mut self, ctx: &egui::Context) {
        let Some(p) = &self.pending else {
            self.rp_checked_for = None;
            self.rp_status = None;
            self.rp_job = None;
            return;
        };
        if p.ask_restore_point && self.rp_checked_for.as_deref() != Some(p.id.as_str()) {
            self.rp_checked_for = Some(p.id.clone());
            self.rp_status = None;
            self.rp_job = Some(spawn_job(ctx, optimize::latest_restore_point));
        }

        let mut close = false;
        let mut run_mode: Option<bool> = None; // Some(true) = create restore point first, Some(false) = run as-is
        let rp_status_snap = self.rp_status.clone();
        let rp_checking = self.rp_job.is_some();
        let frame = egui::Frame::new().fill(PANEL).stroke(Stroke::new(1.0, LINE)).corner_radius(CornerRadius::same(4)).inner_margin(Margin::same(26));
        egui::Modal::new(egui::Id::unique("fix-modal")).frame(frame).backdrop_color(Color32::from_black_alpha(200)).show(ctx, |ui| {
            ui.set_width(640.0);
            ui.label(RichText::new(&p.name).font(semibold(16.0)).color(FG));
            ui.add_space(4.0);
            if !p.plan.summary.is_empty() {
                ui.add(egui::Label::new(RichText::new(&p.plan.summary).color(DIM)).wrap());
            }

            if p.ask_restore_point {
                ui.add_space(12.0);
                egui::Frame::new().fill(BG).stroke(Stroke::new(1.0, LINE)).corner_radius(CornerRadius::same(3)).inner_margin(Margin::same(12)).show(ui, |ui| {
                    ui.label(RichText::new("SYSTEM RESTORE POINT").font(semibold(10.0)).color(DIM).extra_letter_spacing(1.2));
                    ui.add_space(4.0);
                    match (&rp_status_snap, rp_checking) {
                        (_, true) | (None, _) => {
                            ui.label(RichText::new("Checking existing Windows restore points…").font(sans(12.5)).color(DIM));
                        }
                        (Some(Ok(Some(rp))), false) => {
                            let age = rp.age_days.map(|d| if d == 0 { "today".into() } else if d == 1 { "yesterday".into() } else { format!("{d} days ago") }).unwrap_or_default();
                            ui.label(RichText::new(format!("Latest: \"{}\" — {} ({age})", rp.description, rp.created)).font(sans(12.5)).color(FG));
                            ui.label(RichText::new("You can use it or create a fresh restore point before applying these changes.").font(sans(12.0)).color(DIM));
                        }
                        (Some(Ok(None)), false) => {
                            ui.label(RichText::new("No System Restore Point found. Creating one first is strongly recommended.").font(sans(12.5)).color(SIGNAL));
                        }
                        (Some(Err(e)), false) => {
                            ui.add(egui::Label::new(RichText::new(format!("Couldn't check existing restore points ({}). You can still create one when the admin prompt opens.", e.lines().next().unwrap_or("needs admin"))).font(sans(12.0)).color(DIM)).wrap());
                        }
                    }
                });
            }

            ui.add_space(14.0);
            match &p.plan.action {
                fix::Action::Open { target } => {
                    ui.label(RichText::new(format!("Opens {target}. You make the change.")).color(FG));
                }
                fix::Action::Script { script, admin } => {
                    ui.label(RichText::new(if *admin { "Runs as administrator (Windows will ask). Live output streams in the next dialog." } else { "Runs as you. Live output streams in the next dialog." }).font(sans(12.5)).color(FG));
                    ui.add_space(8.0);
                    egui::Frame::new().fill(BG).stroke(Stroke::new(1.0, LINE)).inner_margin(Margin::same(12)).show(ui, |ui| {
                        egui::ScrollArea::vertical().max_height(220.0).show(ui, |ui| {
                            let mut text = script.clone();
                            ui.add(egui::TextEdit::multiline(&mut text).code_editor().interactive(false).frame(egui::Frame::NONE).desired_width(f32::INFINITY));
                        });
                    });
                }
            }
            ui.add_space(18.0);
            ui.horizontal_wrapped(|ui| {
                if p.ask_restore_point && matches!(p.plan.action, fix::Action::Script { .. }) {
                    let has_recent = matches!(&rp_status_snap, Some(Ok(Some(rp))) if rp.age_days.is_some_and(|d| d <= 7));
                    if has_recent {
                        if ui.add(flat_button("Use existing & run", true)).clicked() {
                            run_mode = Some(false);
                        }
                        ui.add_space(8.0);
                        if ui.add(flat_button("Create new & run", false)).clicked() {
                            run_mode = Some(true);
                        }
                    } else {
                        if ui.add(flat_button("Create restore point & run", true)).clicked() {
                            run_mode = Some(true);
                        }
                        ui.add_space(8.0);
                        if ui.add(flat_button("Run without restore point", false)).clicked() {
                            run_mode = Some(false);
                        }
                    }
                } else {
                    let label = if matches!(p.plan.action, fix::Action::Open { .. }) { "Open" } else { "Run" };
                    if ui.add(flat_button(label, true)).clicked() {
                        run_mode = Some(false);
                    }
                }
                ui.add_space(8.0);
                if ui.add(flat_button("Cancel", false)).clicked() {
                    close = true;
                }
            });
        });
        if let Some(with_rp) = run_mode {
            let mut p = self.pending.take().unwrap();
            self.rp_checked_for = None;
            self.rp_status = None;
            self.rp_job = None;
            if with_rp {
                let desc = format!("argus before {}", p.name);
                p.plan = optimize::prepend_restore_point(&p.plan, &desc);
            }
            self.start_streaming(ctx, p);
        } else if close {
            self.pending = None;
            self.rp_checked_for = None;
            self.rp_status = None;
            self.rp_job = None;
        }
    }

    fn console_dialog(&mut self, ctx: &egui::Context) {
        let Some(c) = &self.console else { return };
        let mut close = false;
        let frame = egui::Frame::new().fill(PANEL).stroke(Stroke::new(1.0, LINE)).corner_radius(CornerRadius::same(4)).inner_margin(Margin::same(22));
        egui::Modal::new(egui::Id::unique("console-modal")).frame(frame).backdrop_color(Color32::from_black_alpha(180)).show(ctx, |ui| {
            ui.set_width(660.0);
            ui.horizontal(|ui| {
                ui.label(RichText::new(&c.title).font(semibold(15.5)).color(FG));
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    let (label, col) = match &c.done {
                        None => ("running…", FG),
                        Some(Ok(())) => ("succeeded", FG),
                        Some(Err(_)) => ("failed", SIGNAL),
                    };
                    ui.label(RichText::new(label).font(sans(12.0)).color(col));
                });
            });
            ui.add_space(10.0);
            egui::Frame::new().fill(BG).stroke(Stroke::new(1.0, LINE)).inner_margin(Margin::same(12)).show(ui, |ui| {
                egui::ScrollArea::vertical().max_height(280.0).stick_to_bottom(true).show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    if c.lines.is_empty() {
                        ui.label(RichText::new("Waiting for output (accept the Windows admin prompt if shown)…").monospace().size(12.0).color(DIM));
                    } else {
                        for line in &c.lines {
                            let col = if line.starts_with("ERROR:") { SIGNAL } else if line.starts_with(">>>") || line.starts_with('[') { FG } else { DIM };
                            ui.add(egui::Label::new(RichText::new(line).monospace().size(12.0).color(col)).wrap());
                        }
                    }
                });
            });
            ui.add_space(14.0);
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if ui.add(flat_button(if c.done.is_some() { "Close" } else { "Run in background" }, c.done.is_some())).clicked() {
                    close = true;
                }
                ui.add_space(8.0);
                if ui.add(flat_button("Copy output", false)).clicked() {
                    ui.ctx().copy_text(c.lines.join("\n"));
                }
            });
        });
        if close {
            self.console = None;
        }
    }
}

impl eframe::App for App {
    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        let ctx = ui.ctx().clone();
        if !self.caption_set {
            self.caption_set = true;
            match_title_bar();
        }
        self.poll(&ctx);
        egui::Panel::left("nav")
            .exact_size(200.0)
            .resizable(false)
            .frame(egui::Frame::new().fill(PANEL).inner_margin(Margin::symmetric(8, 18)))
            .show(ui, |ui| {
                self.sidebar(ui);
                // Crisp vertical split border between sidebar and main content (inspired by LMNinja's splitColor).
                let r = ui.max_rect();
                ui.painter().line_segment([egui::pos2(r.right() + 8.0, r.top() - 18.0), egui::pos2(r.right() + 8.0, r.bottom() + 18.0)], Stroke::new(1.0, LINE));
            });
        self.activity_drawer(ui);
        egui::CentralPanel::default().frame(egui::Frame::new().fill(BG).inner_margin(Margin { left: 36, right: 30, top: 22, bottom: 18 })).show(ui, |ui| {
            // Consistent page header + bottom hairline rule across every tab.
            ui.horizontal(|ui| {
                ui.label(RichText::new(self.page_title()).font(semibold(28.0)).color(FG));
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    if ui.add(flat_button("Session activity", false)).clicked() {
                        self.activity_open = !self.activity_open;
                    }
                });
            });
            if let Some(sub) = self.page_subtitle() {
                ui.add_space(2.0);
                ui.label(RichText::new(sub).font(sans(12.5)).color(DIM));
            }
            ui.add_space(12.0);
            hline(ui);
            ui.add_space(16.0);
            if let Some(msg) = self.message.clone() {
                let bad = msg.contains("failed") || msg.contains("Couldn't");
                let banner = egui::Frame::new().fill(HOVER).inner_margin(Margin { left: 14, right: 6, top: 6, bottom: 6 }).show(ui, |ui| {
                    ui.horizontal(|ui| {
                        ui.add(egui::Label::new(RichText::new(msg).font(sans(12.5)).color(FG)).wrap());
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            if icon_button(ui, icon::CLOSE, "Dismiss").clicked() {
                                self.message = None;
                            }
                        });
                    });
                });
                // Drawn after the frame so it spans the banner, not the rest of the page.
                let r = banner.response.rect;
                ui.painter().rect_filled(egui::Rect::from_min_size(r.min, Vec2::new(2.0, r.height())), CornerRadius::ZERO, if bad { SIGNAL } else { FG });
                ui.add_space(14.0);
            }
            if let Err(e) = &self.cfg {
                ui.label(RichText::new(format!("checks.toml: {e}")).font(sans(12.5)).color(SIGNAL));
                ui.add_space(8.0);
            }
            match self.tab {
                Tab::Log => self.log_page(ui),
                tab => {
                    egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
                        ui.set_width(ui.available_width() - 14.0);
                        match tab {
                            Tab::Overview => self.overview_page(ui),
                            Tab::Checks => self.checks_page(ui),
                            Tab::Findings => self.findings_page(ui),
                            Tab::Maintenance => self.maintenance_page(ui),
                            Tab::Optimize => self.optimize_page(ui),
                            Tab::Cleanup => self.cleanup_page(ui),
                            _ => self.settings_page(ui),
                        }
                    });
                }
            }
        });
        self.confirm_dialog(&ctx);
        self.preset_confirm_dialog(&ctx);
        self.console_dialog(&ctx);
    }
}

fn separator(ui: &mut egui::Ui) {
    ui.add_space(14.0);
    let (r, _) = ui.allocate_exact_size(Vec2::new(ui.available_width(), 1.0), Sense::hover());
    ui.painter().rect_filled(r, CornerRadius::ZERO, LINE);
    ui.add_space(14.0);
}

fn hline(ui: &mut egui::Ui) {
    let (r, _) = ui.allocate_exact_size(Vec2::new(ui.available_width(), 1.0), Sense::hover());
    ui.painter().rect_filled(r, CornerRadius::ZERO, LINE);
}

fn kv(ui: &mut egui::Ui, key: &str, value: &str, bad: bool) {
    ui.horizontal(|ui| {
        fixed(ui, LABEL_W, |ui| {
            ui.label(RichText::new(key).color(DIM));
        });
        ui.add(egui::Label::new(RichText::new(value).font(sans(12.5)).color(if bad { SIGNAL } else { FG })).wrap());
    });
}

fn ago(now: chrono::DateTime<chrono::Local>, t: chrono::DateTime<chrono::Local>) -> String {
    let d = now - t;
    let when = t.format("%d %b %H:%M");
    match (d.num_days(), d.num_hours(), d.num_minutes()) {
        (days, _, _) if days >= 2 => format!("{when} ({days} days ago)"),
        (1, _, _) => format!("{when} (yesterday)"),
        (_, h, _) if h >= 1 => format!("{when} ({h} h ago)"),
        (_, _, m) => format!("{when} ({} min ago)", m.max(0)),
    }
}

/// A text cut to fit `width`, with an ellipsis when it doesn't.
fn elide(ui: &egui::Ui, text: &str, font: &FontId, width: f32) -> String {
    let fits = |t: &str| ui.painter().layout_no_wrap(t.to_string(), font.clone(), FG).size().x <= width;
    if fits(text) {
        return text.to_string();
    }
    let chars: Vec<char> = text.chars().collect();
    let (mut lo, mut hi) = (0, chars.len());
    while lo < hi {
        let mid = (lo + hi).div_ceil(2);
        if fits(&format!("{}…", chars[..mid].iter().collect::<String>())) {
            lo = mid;
        } else {
            hi = mid - 1;
        }
    }
    format!("{}…", chars[..lo].iter().collect::<String>())
}

/// Every check run of the last week as a tick on a time axis, taller and red where problems were found.
fn timeline(ui: &mut egui::Ui, runs: &[state::Run], now: chrono::DateTime<chrono::Local>) {
    let w = ui.available_width();
    let (rect, resp) = ui.allocate_exact_size(Vec2::new(w, 50.0), Sense::hover());
    let strip = egui::Rect::from_min_size(rect.min, Vec2::new(w, 28.0));
    let start = now - chrono::Duration::days(7);
    let span = (now - start).num_seconds() as f32;
    let x_of = |t: chrono::DateTime<chrono::Local>| strip.left() + ((t - start).num_seconds() as f32 / span).clamp(0.0, 1.0) * w;
    let p = ui.painter();
    p.line_segment([strip.left_bottom(), strip.right_bottom()], Stroke::new(1.0, LINE));
    for d in 0..=7 {
        let Some(midnight) = (now.date_naive() - chrono::Days::new(d)).and_hms_opt(0, 0, 0).and_then(|m| m.and_local_timezone(chrono::Local).single()) else { continue };
        if midnight < start {
            continue;
        }
        let x = x_of(midnight);
        p.line_segment([egui::pos2(x, strip.bottom()), egui::pos2(x, strip.bottom() + 5.0)], Stroke::new(1.0, FAINT));
        if strip.right() - x > 50.0 {
            p.text(egui::pos2(x + 5.0, strip.bottom() + 7.0), egui::Align2::LEFT_TOP, midnight.format("%a %d").to_string(), sans(11.0), DIM);
        }
    }
    let recent: Vec<&state::Run> = runs.iter().filter(|r| r.time >= start).collect();
    for r in &recent {
        let x = x_of(r.time);
        let (h, c) = if r.problems > 0 { (strip.height(), SIGNAL) } else { (strip.height() * 0.55, FG.gamma_multiply(0.75)) };
        p.line_segment([egui::pos2(x, strip.bottom()), egui::pos2(x, strip.bottom() - h)], Stroke::new(1.5, c));
    }
    if recent.is_empty() {
        p.text(strip.left_center(), egui::Align2::LEFT_CENTER, "Runs appear here from the next check.", sans(13.0), DIM);
    }
    if let Some(pos) = resp.hover_pos() {
        if let Some(r) = recent.iter().min_by_key(|r| (x_of(r.time) - pos.x).abs() as i32).filter(|r| (x_of(r.time) - pos.x).abs() < 6.0) {
            let what = if r.problems == 0 { "all fine".to_string() } else { format!("{} problem{}", r.problems, if r.problems == 1 { "" } else { "s" }) };
            resp.on_hover_text(format!("{}  ·  {what}", r.time.format("%a %d %b %H:%M")));
        }
    }
}

struct Figure {
    value: String,
    unit: &'static str,
    label: String,
    note: String,
    /// How much is left, 0 to 1, drawn as a thin bar.
    gauge: Option<f32>,
    bad: bool,
    tab: Tab,
}

/// Key figures side by side, split by hairlines; each column clicks through to its tab.
fn figure_row(ui: &mut egui::Ui, figs: &[Figure]) -> Option<Tab> {
    let w = ui.available_width();
    let col = w / figs.len() as f32;
    let h = 132.0;
    let (rect, _) = ui.allocate_exact_size(Vec2::new(w, h), Sense::hover());
    let mut go = None;
    for (i, f) in figs.iter().enumerate() {
        let r = egui::Rect::from_min_size(rect.min + Vec2::new(col * i as f32, 0.0), Vec2::new(col, h));
        let resp = ui.interact(r, ui.scope_id().with(("figure", i)), Sense::click());
        let p = ui.painter();
        if resp.hovered() {
            p.rect_filled(r, CornerRadius::ZERO, HOVER);
            ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
        }
        if i > 0 {
            p.line_segment([r.left_top(), r.left_bottom()], Stroke::new(1.0, LINE));
        }
        let x = r.left() + if i == 0 { 0.0 } else { 22.0 };
        let inner = r.right() - x - 22.0;
        let color = if f.bad { SIGNAL } else { FG };
        let vr = p.text(egui::pos2(x, r.top() + 20.0), egui::Align2::LEFT_TOP, &f.value, semibold(40.0), color);
        if !f.unit.is_empty() {
            p.text(egui::pos2(vr.right() + 6.0, vr.bottom() - 9.0), egui::Align2::LEFT_BOTTOM, f.unit, sans(15.0), DIM);
        }
        p.text(egui::pos2(x, vr.bottom() + 2.0), egui::Align2::LEFT_TOP, elide(ui, &f.label, &sans(13.5), inner), sans(13.5), FG);
        p.text(egui::pos2(x, vr.bottom() + 22.0), egui::Align2::LEFT_TOP, elide(ui, &f.note, &sans(12.0), inner), sans(12.0), DIM);
        if let Some(g) = f.gauge {
            let y = r.bottom() - 14.0;
            p.line_segment([egui::pos2(x, y), egui::pos2(x + inner, y)], Stroke::new(2.0, LINE));
            p.line_segment([egui::pos2(x, y), egui::pos2(x + inner * g.clamp(0.0, 1.0), y)], Stroke::new(2.0, color));
        }
        if resp.clicked() {
            go = Some(f.tab);
        }
    }
    go
}

/// A quiet one-line row: name, state, and a chevron; clicks through.
fn minor_row(ui: &mut egui::Ui, title: &str, detail: &str) -> bool {
    let w = ui.available_width();
    let (rect, resp) = ui.allocate_exact_size(Vec2::new(w, 42.0), Sense::click());
    let p = ui.painter();
    if resp.hovered() {
        p.rect_filled(rect, CornerRadius::ZERO, HOVER);
        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
    }
    p.text(rect.left_center(), egui::Align2::LEFT_CENTER, title, sans(14.0), FG);
    p.text(rect.left_center() + Vec2::new(200.0, 0.0), egui::Align2::LEFT_CENTER, detail, sans(13.0), DIM);
    p.text(rect.right_center() - Vec2::new(10.0, 0.0), egui::Align2::RIGHT_CENTER, icon::RIGHT, icon_font(11.0), if resp.hovered() { FG } else { FAINT });
    p.line_segment([rect.left_bottom(), rect.right_bottom()], Stroke::new(1.0, LINE));
    resp.clicked()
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

fn pill_tag(ui: &mut egui::Ui, label: &str, color: Color32) {
    let font = semibold(9.5);
    let galley = ui.painter().layout_no_wrap(label.to_string(), font.clone(), color);
    let (rect, _) = ui.allocate_exact_size(galley.size() + Vec2::new(8.0, 4.0), Sense::hover());
    ui.painter().rect_stroke(rect, CornerRadius::same(2), Stroke::new(1.0, LINE), egui::StrokeKind::Inside);
    ui.painter().text(rect.center(), egui::Align2::CENTER_CENTER, label, font, color);
}

fn section_heading(ui: &mut egui::Ui, title: &str) {
    ui.add_space(22.0);
    group_heading(ui, title);
    hline(ui);
    ui.add_space(6.0);
}

fn settings_section(ui: &mut egui::Ui, title: &str) {
    ui.add_space(26.0);
    group_heading(ui, title);
    ui.add_space(4.0);
    hline(ui);
}

/// A setting: title and explanation on the left, its control on the right, a line underneath.
fn setting_row(ui: &mut egui::Ui, title: &str, desc: &str, control: impl FnOnce(&mut egui::Ui)) {
    let w = ui.available_width();
    let control_w = 440.0;
    ui.add_space(12.0);
    ui.horizontal(|ui| {
        ui.allocate_ui_with_layout(Vec2::new((w - control_w).max(240.0), 0.0), Layout::top_down(Align::Min), |ui| {
            ui.set_width((w - control_w).max(240.0));
            ui.label(RichText::new(title).color(FG));
            ui.add(egui::Label::new(RichText::new(desc).color(DIM).size(12.5)).wrap());
        });
        ui.with_layout(Layout::right_to_left(Align::Center), control);
    });
    ui.add_space(12.0);
    hline(ui);
}

/// An on/off switch. Returns true when flipped.
fn toggle(ui: &mut egui::Ui, on: &mut bool) -> bool {
    let (rect, resp) = ui.allocate_exact_size(Vec2::new(36.0, 18.0), Sense::click());
    if resp.hovered() {
        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
    }
    if resp.clicked() {
        *on = !*on;
    }
    let p = ui.painter();
    let r = CornerRadius::same(2);
    let knob = |x: f32| egui::Rect::from_center_size(egui::pos2(x, rect.center().y), Vec2::splat(10.0));
    if *on {
        p.rect_filled(rect, r, ACCENT);
        p.rect_filled(knob(rect.right() - 9.0), CornerRadius::same(1), BG);
    } else {
        let c = if resp.hovered() { FG } else { DIM };
        p.rect_stroke(rect, r, Stroke::new(1.0, if resp.hovered() { DIM } else { FAINT }), egui::StrokeKind::Inside);
        p.rect_filled(knob(rect.left() + 9.0), CornerRadius::same(1), c);
    }
    resp.clicked()
}

/// A row of choices with the selected one highlighted. Returns the newly picked value.
fn segmented<T: PartialEq + Copy>(ui: &mut egui::Ui, options: &[(&str, T)], selected: Option<T>) -> Option<T> {
    let mut picked = None;
    egui::Frame::new().stroke(Stroke::new(1.0, LINE)).corner_radius(CornerRadius::same(2)).inner_margin(Margin::same(2)).show(ui, |ui| {
        ui.spacing_mut().item_spacing.x = 2.0;
        ui.horizontal(|ui| {
            // Inside a right-to-left row the cells are placed from the right, so feed them reversed.
            let rtl = ui.layout().main_dir() == egui::Direction::RightToLeft;
            let order: Vec<&(&str, T)> = if rtl { options.iter().rev().collect() } else { options.iter().collect() };
            for (label, value) in order {
                let sel = selected == Some(*value);
                let galley = ui.painter().layout_no_wrap(label.to_string(), sans(12.5), FG);
                let (rect, resp) = ui.allocate_exact_size(galley.size() + Vec2::new(20.0, 10.0), Sense::click());
                if sel {
                    ui.painter().rect_filled(rect, CornerRadius::same(1), ACCENT.gamma_multiply(0.14));
                } else if resp.hovered() {
                    ui.painter().rect_filled(rect, CornerRadius::same(1), HOVER);
                }
                if resp.hovered() {
                    ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
                }
                let color = if sel { ACCENT } else if resp.hovered() { FG } else { DIM };
                ui.painter().text(rect.center(), egui::Align2::CENTER_CENTER, *label, sans(12.5), color);
                if resp.clicked() && !sel {
                    picked = Some(*value);
                }
            }
        });
    });
    picked
}

fn short_ago(now: chrono::DateTime<chrono::Local>, t: chrono::DateTime<chrono::Local>) -> String {
    let d = now - t;
    match (d.num_days(), d.num_hours()) {
        (days, _) if days >= 1 => format!("{days} day{} ago", if days == 1 { "" } else { "s" }),
        (_, h) if h >= 1 => format!("{h} h ago"),
        _ => "just now".into(),
    }
}

/// Small tracked capitals, the only heading style below the page title.
fn group_heading(ui: &mut egui::Ui, text: &str) {
    ui.label(RichText::new(text.to_uppercase()).font(semibold(11.0)).color(DIM).extra_letter_spacing(1.4));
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
        glyph(ui, icon::SEARCH, 12.0, FAINT);
        let r = ui.add(egui::TextEdit::singleline(text).font(sans(13.0)).hint_text(RichText::new(hint).font(sans(13.0)).color(FAINT)).desired_width(220.0).frame(egui::Frame::NONE));
        if ui.input(|i| i.modifiers.command && i.key_pressed(egui::Key::F)) {
            r.request_focus();
        }
        if !text.is_empty() && icon_button(ui, icon::CLOSE, "Clear").clicked() {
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

/// An icon on its own, or nothing when Windows has no icon font.
fn glyph(ui: &mut egui::Ui, c: char, size: f32, color: Color32) {
    if *ICONS.get().unwrap_or(&false) {
        ui.label(RichText::new(c.to_string()).font(icon_font(size)).color(color));
    }
}

/// A small text action: dim until hovered. Painted once so text never doubles on hover.
fn text_button(ui: &mut egui::Ui, label: &str) -> egui::Response {
    let font = sans(13.0);
    let galley = ui.painter().layout_no_wrap(label.to_string(), font.clone(), FG);
    let (rect, resp) = ui.allocate_exact_size(galley.size() + Vec2::new(4.0, 2.0), Sense::click());
    let hovered = resp.hovered();
    if hovered {
        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
    }
    ui.painter().text(rect.left_center(), egui::Align2::LEFT_CENTER, label, font, if hovered { FG } else { DIM });
    resp
}

/// An icon-only action with its name on hover. Falls back to the name when there's no icon font.
fn icon_button(ui: &mut egui::Ui, c: char, tip: &str) -> egui::Response {
    if !*ICONS.get().unwrap_or(&false) {
        return text_button(ui, tip);
    }
    let (rect, resp) = ui.allocate_exact_size(Vec2::splat(26.0), Sense::click());
    let hovered = resp.hovered();
    if hovered {
        ui.painter().rect_filled(rect, CornerRadius::same(2), HOVER);
        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
    }
    ui.painter().text(rect.center(), egui::Align2::CENTER_CENTER, c, icon_font(13.0), if hovered { ACCENT } else { DIM });
    resp.on_hover_text(tip)
}

/// A bordered button. Primary ones are white and fill on hover.
struct Flat<'a> {
    label: &'a str,
    primary: bool,
    icon: Option<char>,
    width: f32,
}

fn flat_button(label: &str, primary: bool) -> Flat<'_> { Flat { label, primary, icon: None, width: 80.0 } }

impl Flat<'_> {
    fn icon(mut self, c: char) -> Self {
        self.icon = Some(c);
        self
    }

    fn width(mut self, w: f32) -> Self {
        self.width = w;
        self
    }
}

impl egui::Widget for Flat<'_> {
    fn ui(self, ui: &mut egui::Ui) -> egui::Response {
        let text = self.label.to_string();
        let font = sans(13.0);
        let galley = ui.painter().layout_no_wrap(text.clone(), font.clone(), FG);
        let show_icon = self.icon.filter(|_| *ICONS.get().unwrap_or(&false));
        let icon_w = if show_icon.is_some() { 20.0 } else { 0.0 };
        let size = Vec2::new((galley.size().x + icon_w + 28.0).max(self.width), 30.0);
        let (rect, resp) = ui.allocate_exact_size(size, Sense::click());
        let enabled = ui.is_enabled();
        let hovered = enabled && resp.hovered();
        let (fill, stroke, color) = match (enabled, self.primary, hovered) {
            (false, _, _) => (Color32::TRANSPARENT, LINE, FAINT),
            (_, true, true) => (ACCENT, ACCENT, BG),
            (_, true, false) => (Color32::TRANSPARENT, ACCENT.gamma_multiply(0.7), ACCENT),
            (_, false, true) => (HOVER, DIM, FG),
            (_, false, false) => (Color32::TRANSPARENT, LINE, FG),
        };
        let p = ui.painter();
        p.rect_filled(rect, CornerRadius::same(3), fill);
        p.rect_stroke(rect, CornerRadius::same(3), Stroke::new(1.0, stroke), egui::StrokeKind::Inside);
        let start = rect.center().x - (galley.size().x + icon_w) / 2.0;
        if let Some(c) = show_icon {
            p.text(egui::pos2(start, rect.center().y), egui::Align2::LEFT_CENTER, c, icon_font(12.0), color);
        }
        p.text(egui::pos2(start + icon_w, rect.center().y), egui::Align2::LEFT_CENTER, text, font, color);
        if hovered {
            ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
        }
        resp
    }
}

/// A sidebar entry: icon and name, highlighted with a centered vertical red pill when selected (inspired by LMNinja).
fn nav_item(ui: &mut egui::Ui, selected: bool, c: char, label: &str, badge: Option<&str>) -> bool {
    let (rect, resp) = ui.allocate_exact_size(Vec2::new(ui.available_width(), 36.0), Sense::click());
    let hovered = resp.hovered();
    let p = ui.painter();
    if selected {
        p.rect_filled(rect, CornerRadius::same(4), HOVER);
        // Inset rounded indicator bar instead of a full-height edge stripe.
        let bar = egui::Rect::from_min_max(
            egui::pos2(rect.left(), rect.top() + rect.height() * 0.22),
            egui::pos2(rect.left() + 3.0, rect.bottom() - rect.height() * 0.22),
        );
        p.rect_filled(bar, CornerRadius::same(2), SIGNAL);
    } else if hovered {
        p.rect_filled(rect, CornerRadius::same(4), HOVER.gamma_multiply(0.75));
    }
    if hovered {
        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
    }
    let icon_color = if selected { SIGNAL } else if hovered { FG } else { DIM };
    let text_color = if selected || hovered { FG } else { DIM };
    let mut x = rect.left() + 14.0;
    if *ICONS.get().unwrap_or(&false) {
        p.text(egui::pos2(x, rect.center().y), egui::Align2::LEFT_CENTER, c, icon_font(14.0), icon_color);
        x += 26.0;
    }
    p.text(egui::pos2(x, rect.center().y), egui::Align2::LEFT_CENTER, label, if selected { semibold(13.0) } else { sans(13.0) }, text_color);
    if let Some(b) = badge {
        p.text(rect.right_center() - Vec2::new(12.0, 0.0), egui::Align2::RIGHT_CENTER, b, semibold(11.5), SIGNAL);
    }
    resp.clicked()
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
    let mono_fam = fonts.families.entry(FontFamily::Monospace).or_default();
    mono_fam.insert(0, "plex-mono".into());
    if sym {
        mono_fam.push("symbols".into());
    }
    let mut semi_fam = vec!["plex-semi".to_string()];
    semi_fam.extend(prop.clone());
    fonts.families.insert(FontFamily::Name("semi".into()), semi_fam);
    let mut icon_fam = if icons { vec!["icons".to_string()] } else { vec![] };
    icon_fam.extend(prop);
    fonts.families.insert(FontFamily::Name("icons".into()), icon_fam);
    ctx.set_fonts(fonts);

    let mut v = egui::Visuals::dark();
    v.panel_fill = BG;
    v.window_fill = PANEL;
    v.window_stroke = Stroke::new(1.0, LINE);
    v.extreme_bg_color = PANEL;
    v.faint_bg_color = BG;
    v.override_text_color = Some(FG);
    v.hyperlink_color = ACCENT;
    v.selection.bg_fill = ACCENT.gamma_multiply(0.25);
    v.selection.stroke = Stroke::new(1.0, ACCENT);
    v.text_cursor.stroke = Stroke::new(2.0, ACCENT);
    v.window_corner_radius = CornerRadius::same(2);
    v.menu_corner_radius = CornerRadius::same(2);
    v.window_shadow = egui::Shadow::NONE;
    v.popup_shadow = egui::Shadow::NONE;
    for w in [&mut v.widgets.noninteractive, &mut v.widgets.inactive, &mut v.widgets.hovered, &mut v.widgets.active, &mut v.widgets.open] {
        w.corner_radius = CornerRadius::same(2);
        w.bg_fill = HOVER;
        w.weak_bg_fill = BG;
        w.bg_stroke = Stroke::new(1.0, LINE);
        w.fg_stroke = Stroke::new(1.0, FG);
        w.expansion = 0.0;
    }
    v.widgets.hovered.bg_stroke = Stroke::new(1.0, DIM);
    v.widgets.hovered.weak_bg_fill = HOVER;
    v.widgets.active.bg_stroke = Stroke::new(1.0, ACCENT);
    v.widgets.inactive.bg_fill = FAINT;
    v.widgets.hovered.bg_fill = DIM;
    v.widgets.active.bg_fill = ACCENT;
    ctx.set_visuals(v);

    ctx.all_styles_mut(|s| {
        use egui::TextStyle::*;
        s.text_styles.insert(Body, FontId::proportional(14.0));
        s.text_styles.insert(Button, sans(13.0));
        s.text_styles.insert(Small, FontId::proportional(12.0));
        s.text_styles.insert(Heading, semibold(16.0));
        s.text_styles.insert(Monospace, FontId::monospace(12.5));
        s.spacing.item_spacing = Vec2::new(8.0, 4.0);
        s.spacing.button_padding = Vec2::new(12.0, 4.0);
        s.spacing.scroll = egui::style::ScrollStyle::thin();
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

pub fn run(tab: Option<&str>) {
    let tab = tab.map(|t| t.trim_start_matches(&format!("{}:", crate::notify::PROTOCOL)).trim_matches('/'));
    let tab = match tab {
        Some("findings") => Tab::Findings,
        Some("maintenance") => Tab::Maintenance,
        Some("optimize") => Tab::Optimize,
        Some("cleanup") => Tab::Cleanup,
        Some("log") => Tab::Log,
        Some("settings") => Tab::Settings,
        Some("checks") => Tab::Checks,
        _ => Tab::Overview,
    };
    let Some(_instance) = state::SingleInstance::try_new(WINDOW_MUTEX) else {
        focus_existing();
        return;
    };
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_title(TITLE)
            .with_inner_size([960.0, 680.0])
            .with_min_inner_size([720.0, 420.0])
            .with_icon(egui::IconData { rgba: tray::icon_rgba(tray::light_for(&state::load()), 64), width: 64, height: 64 }),
        ..Default::default()
    };
    let _ = eframe::run_native(TITLE, options, Box::new(move |cc| Ok(Box::new(App::new(&cc.egui_ctx, tab)))));
}

/// Windows 11 draws the title bar in the app's own colours; older Windows ignores this.
fn match_title_bar() {
    use windows_sys::Win32::Graphics::Dwm::{DwmSetWindowAttribute, DWMWA_CAPTION_COLOR, DWMWA_TEXT_COLOR};
    use windows_sys::Win32::UI::WindowsAndMessaging::FindWindowW;
    let title = state::wide(TITLE);
    let colorref = |c: Color32| c.r() as u32 | (c.g() as u32) << 8 | (c.b() as u32) << 16;
    unsafe {
        let h = FindWindowW(std::ptr::null(), title.as_ptr());
        if h.is_null() {
            return;
        }
        for (attr, c) in [(DWMWA_CAPTION_COLOR, PANEL), (DWMWA_TEXT_COLOR, DIM)] {
            let v = colorref(c);
            DwmSetWindowAttribute(h, attr as u32, &v as *const u32 as *const _, 4);
        }
    }
}

fn focus_existing() {
    use windows_sys::Win32::UI::WindowsAndMessaging::{FindWindowW, SetForegroundWindow, ShowWindow, SW_RESTORE};
    let title = state::wide(TITLE);
    unsafe {
        let h = FindWindowW(std::ptr::null(), title.as_ptr());
        if !h.is_null() {
            ShowWindow(h, SW_RESTORE);
            SetForegroundWindow(h);
        }
    }
}
