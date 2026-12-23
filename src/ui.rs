use crate::config::{self, Check, Config};
use crate::state::{self, AppState, Status};
use crate::{checks, fix, tray};
use eframe::egui::{self, Align, Color32, CornerRadius, FontFamily, FontId, Layout, Margin, RichText, Sense, Stroke, UiBuilder, Vec2};
use std::sync::mpsc::{self, Receiver};
use std::time::{Duration, Instant};

pub const WINDOW_MUTEX: &str = "Local\\SettingsWatchdogWindow";
pub const TITLE: &str = "Settings Watchdog";

// Three greys for everything, plus one signal colour reserved for problems.
const BG: Color32 = Color32::from_rgb(18, 18, 18);
const FG: Color32 = Color32::from_rgb(230, 230, 230);
const DIM: Color32 = Color32::from_rgb(125, 125, 125);
const LINE: Color32 = Color32::from_rgb(44, 44, 44);
const SIGNAL: Color32 = Color32::from_rgb(232, 98, 72);

const ROW_H: f32 = 28.0;

fn semibold(size: f32) -> FontId { FontId::new(size, FontFamily::Name("semi".into())) }

#[derive(PartialEq, Clone, Copy)]
enum Tab {
    Checks,
    Findings,
    Log,
    Settings,
}

#[derive(PartialEq, Clone, Copy)]
enum LogFilter {
    All,
    Problems,
    Fixes,
}

struct PendingFix {
    check: Check,
    plan: fix::Plan,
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
    pending_fix: Option<PendingFix>,
    fixing: Option<(String, Receiver<Result<String, String>>)>,
    message: Option<String>,
    startup_enabled: bool,
}

impl App {
    pub fn new(ctx: &egui::Context) -> Self {
        setup_style(ctx);
        App {
            cfg: config::load(),
            st: state::load(),
            st_mtime: state::modified_time(),
            last_reload: Instant::now(),
            tab: Tab::Checks,
            search: String::new(),
            show_dismissed: false,
            log_filter: LogFilter::All,
            log_search: String::new(),
            log_lines: state::read_log_tail(2000),
            running: None,
            pending_fix: None,
            fixing: None,
            message: None,
            startup_enabled: startup_entry_enabled(),
        }
    }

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
        if let Some((name, rx)) = &self.fixing {
            if let Ok(r) = rx.try_recv() {
                let name = name.clone();
                self.fixing = None;
                self.message = Some(match r {
                    Ok(_) => format!("Fixed: {name}. Re-checking."),
                    Err(e) => format!("Fix failed for {name}: {e}"),
                });
                self.start_check(ctx);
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

    fn header(&mut self, ui: &mut egui::Ui) {
        ui.horizontal(|ui| {
            ui.label(RichText::new("Watchdog").font(semibold(16.0)).color(FG));
            ui.add_space(24.0);
            let nf = self.st.counts().2;
            let findings = if nf > 0 { format!("Findings {nf}") } else { "Findings".into() };
            for (t, label) in [(Tab::Checks, "Checks".to_string()), (Tab::Findings, findings), (Tab::Log, "Log".into()), (Tab::Settings, "Settings".into())] {
                tab_link(ui, &mut self.tab, t, &label);
                ui.add_space(14.0);
            }
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if self.running.is_some() {
                    ui.label(RichText::new("checking…").color(DIM));
                } else if text_button(ui, "Check now").clicked() {
                    let ctx = ui.ctx().clone();
                    self.start_check(&ctx);
                }
                ui.add_space(16.0);
                ui.label(self.status_line());
            });
        });
    }

    fn status_line(&self) -> RichText {
        let (ch, cc, _) = self.st.counts();
        let last = self.st.last_run.map(|t| t.format("%H:%M").to_string()).unwrap_or_else(|| "never".into());
        let tray_on = state::SingleInstance::is_running(tray::TRAY_MUTEX);
        let next = match (tray_on, self.st.next_run) {
            (true, Some(n)) => format!(", next {}", n.format("%H:%M")),
            (true, None) => String::new(),
            (false, _) => ", automatic checks off (tray app closed)".into(),
        };
        let problems = ch + cc;
        if problems > 0 {
            RichText::new(format!("{problems} problem{}  ·  checked {last}{next}", if problems == 1 { "" } else { "s" })).color(SIGNAL)
        } else {
            RichText::new(format!("checked {last}{next}")).color(DIM)
        }
    }

    fn checks_page(&mut self, ui: &mut egui::Ui) {
        let Ok(cfg) = self.cfg.clone() else {
            ui.label("Fix checks.toml in Settings, then reload.");
            return;
        };
        let busy = self.fixing.is_some() || self.running.is_some();
        let mut mute_toggle: Option<(String, bool, String)> = None;
        let mut want_fix: Option<PendingFix> = None;

        let problems: Vec<&Check> = cfg
            .checks
            .iter()
            .filter(|c| !self.st.is_muted(&c.id) && self.st.result(&c.id).is_some_and(|r| r.status != Status::Ok))
            .collect();
        if !problems.is_empty() {
            group_heading(ui, "Needs attention");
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
                        if text_button(ui, "Mute").clicked() {
                            mute_toggle = Some((c.id.clone(), true, c.name.clone()));
                        }
                        if r.status == Status::Changed {
                            if let Some(plan) = fix::plan(c, r) {
                                if ui.add_enabled(!busy, flat_button("Fix…", true)).on_hover_text(&plan.summary).clicked() {
                                    want_fix = Some(PendingFix { check: c.clone(), plan });
                                }
                            }
                        }
                    });
                });
                ui.add_space(10.0);
            }
            ui.add_space(8.0);
        }

        ui.add(egui::TextEdit::singleline(&mut self.search).hint_text("Filter").desired_width(240.0).frame(egui::Frame::NONE));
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
            group_heading(ui, g);
            let w = ui.available_width();
            for c in items {
                let res = self.st.result(&c.id);
                let muted = self.st.is_muted(&c.id);
                let (status, status_col) = match (muted, res.map(|r| r.status)) {
                    (true, _) => ("muted", DIM),
                    (_, None) => ("pending", DIM),
                    (_, Some(Status::Ok)) => ("ok", DIM),
                    (_, Some(Status::Changed)) => ("changed", SIGNAL),
                    (_, Some(Status::CantCheck)) => ("can't check", SIGNAL),
                };
                let (rect, resp) = ui.allocate_exact_size(Vec2::new(w, ROW_H), Sense::hover());
                let hovered = resp.hovered();
                if hovered {
                    ui.painter().rect_filled(rect, CornerRadius::ZERO, Color32::from_rgb(26, 26, 26));
                }
                // A child UI drawn into the row's already-reserved rect, so the row isn't laid out twice.
                let mut row = ui.new_child(UiBuilder::new().max_rect(rect).layout(Layout::left_to_right(Align::Center)));
                let name_w = (w * 0.42).max(200.0);
                let detail_w = (w - name_w - 190.0).max(80.0);
                fixed(&mut row, name_w, |ui| {
                    ui.add(egui::Label::new(RichText::new(&c.name).color(if muted { DIM } else { FG })).truncate());
                });
                fixed(&mut row, detail_w, |ui| {
                    ui.add(egui::Label::new(RichText::new(res.map(|r| r.detail.as_str()).unwrap_or("")).color(DIM)).truncate());
                });
                row.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    ui.label(RichText::new(status).color(status_col));
                    if hovered || muted {
                        ui.add_space(12.0);
                        if text_button(ui, if muted { "Unmute" } else { "Mute" }).clicked() {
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
            self.pending_fix = want_fix;
        }
    }

    fn findings_page(&mut self, ui: &mut egui::Ui) {
        ui.horizontal(|ui| {
            ui.label(RichText::new("New startup apps, new Store apps, and removed apps Windows brought back.").color(DIM));
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if text_button(ui, "Dismiss all").clicked() {
                    let _ = state::update(|s| s.findings.iter_mut().for_each(|f| f.dismissed = true));
                    self.reload_state();
                }
                ui.add_space(12.0);
                ui.checkbox(&mut self.show_dismissed, "show dismissed");
            });
        });
        separator(ui);
        let mut dismiss: Option<usize> = None;
        let mut any = false;
        for (i, f) in self.st.findings.iter().enumerate() {
            if f.dismissed && !self.show_dismissed {
                continue;
            }
            any = true;
            ui.horizontal(|ui| {
                ui.label(RichText::new(f.time.format("%d %b %H:%M").to_string()).color(DIM).monospace());
                ui.add_space(8.0);
                ui.add(egui::Label::new(RichText::new(&f.text).color(if f.dismissed { DIM } else { FG })).wrap());
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    if !f.dismissed && text_button(ui, "Dismiss").clicked() {
                        dismiss = Some(i);
                    }
                });
            });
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
            for (f, label) in [(LogFilter::All, "all"), (LogFilter::Problems, "problems"), (LogFilter::Fixes, "fixes")] {
                let sel = self.log_filter == f;
                if ui.add(egui::Label::new(RichText::new(label).color(if sel { FG } else { DIM }).underline_if(sel)).sense(Sense::click())).clicked() {
                    self.log_filter = f;
                }
                ui.add_space(10.0);
            }
            ui.add_space(10.0);
            ui.add(egui::TextEdit::singleline(&mut self.log_search).hint_text("Filter").desired_width(200.0).frame(egui::Frame::NONE));
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if text_button(ui, "Open file").clicked() {
                    let _ = std::process::Command::new("notepad.exe").arg(config::log_file()).spawn();
                }
            });
        });
        separator(ui);
        let search = self.log_search.to_lowercase();
        egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
            // Log lines are "yyyy-MM-dd HH:mm  KIND       text", so the kind sits at a fixed column.
            for l in self.log_lines.iter().rev() {
                let kind = l.get(18..29).unwrap_or("").trim();
                let problem = matches!(kind, "CHANGED" | "NEW" | "CANTCHECK" | "ERROR");
                let keep = match self.log_filter {
                    LogFilter::All => true,
                    LogFilter::Problems => problem,
                    LogFilter::Fixes => matches!(kind, "FIX" | "RESOLVED"),
                };
                if !keep || (!search.is_empty() && !l.to_lowercase().contains(&search)) {
                    continue;
                }
                ui.label(RichText::new(l).monospace().color(if problem { SIGNAL } else if kind == "OK" || kind == "INFO" { DIM } else { FG }));
            }
        });
    }

    fn settings_page(&mut self, ui: &mut egui::Ui) {
        let mut s = self.st.settings.clone();
        let mut changed = false;
        egui::Grid::new("settings").num_columns(2).spacing([32.0, 14.0]).show(ui, |ui| {
            ui.label(RichText::new("Check every").color(DIM));
            changed |= ui.add(egui::Slider::new(&mut s.interval_minutes, 15..=1440).suffix(" min").logarithmic(true)).changed();
            ui.end_row();
            ui.label(RichText::new("First check after sign-in").color(DIM));
            changed |= ui.add(egui::Slider::new(&mut s.first_check_delay_seconds, 0..=900).suffix(" s")).changed();
            ui.end_row();
            ui.label(RichText::new("Gaming").color(DIM));
            changed |= ui.checkbox(&mut s.defer_while_gaming, "Postpone checks during full-screen games").changed();
            ui.end_row();
            ui.label(RichText::new("Notifications").color(DIM));
            changed |= ui.checkbox(&mut s.notifications, "New problems, daily reminder, monthly heartbeat").changed();
            ui.end_row();
            ui.label(RichText::new("Startup").color(DIM));
            if ui.checkbox(&mut self.startup_enabled, "Start the tray app at sign-in").changed() {
                if let Err(e) = set_startup_entry(self.startup_enabled) {
                    self.message = Some(e);
                }
                self.startup_enabled = startup_entry_enabled();
            }
            ui.end_row();
            ui.label(RichText::new("Checks").color(DIM));
            ui.horizontal(|ui| {
                if text_button(ui, "Edit checks.toml").clicked() {
                    let _ = std::process::Command::new("notepad.exe").arg(config::checks_file()).spawn();
                }
                ui.add_space(12.0);
                if text_button(ui, "Reload").clicked() {
                    self.cfg = config::load();
                    self.message = Some(match &self.cfg {
                        Ok(c) => format!("Loaded {} checks.", c.checks.len()),
                        Err(e) => e.clone(),
                    });
                }
                ui.add_space(12.0);
                if text_button(ui, "Open data folder").clicked() {
                    let _ = std::process::Command::new("explorer.exe").arg(config::data_dir()).spawn();
                }
            });
            ui.end_row();
            if !state::SingleInstance::is_running(tray::TRAY_MUTEX) {
                ui.label(RichText::new("Tray app").color(DIM));
                if text_button(ui, "Start it").clicked() {
                    if let Ok(exe) = std::env::current_exe() {
                        let _ = std::process::Command::new(exe).spawn();
                    }
                }
                ui.end_row();
            }
        });
        if changed {
            let s2 = s.clone();
            let _ = state::update(|st| st.settings = s2);
            self.st.settings = s;
            self.st_mtime = state::modified_time();
        }
        separator(ui);
        ui.label(RichText::new(format!("{}  ·  v{}", config::data_dir().display(), env!("CARGO_PKG_VERSION"))).color(DIM).size(12.5));
    }

    fn fix_dialog(&mut self, ctx: &egui::Context) {
        let Some(p) = &self.pending_fix else { return };
        let mut close = false;
        let mut run = false;
        let frame = egui::Frame::new().fill(BG).stroke(Stroke::new(1.0, LINE)).inner_margin(Margin::same(24));
        egui::Modal::new(egui::Id::unique("fix-modal")).frame(frame).backdrop_color(Color32::from_black_alpha(170)).show(ctx, |ui| {
            ui.set_width(620.0);
            ui.label(RichText::new(&p.check.name).font(semibold(16.0)).color(FG));
            ui.add_space(4.0);
            ui.add(egui::Label::new(RichText::new(&p.plan.summary).color(DIM)).wrap());
            ui.add_space(14.0);
            match &p.plan.action {
                fix::Action::Open { target } => {
                    ui.label(RichText::new(format!("Opens {target}. You make the change.")).color(FG));
                }
                fix::Action::Script { script, admin } => {
                    ui.label(RichText::new(if *admin { "Runs as administrator (Windows will ask)." } else { "Runs as you." }).color(FG));
                    ui.add_space(8.0);
                    egui::Frame::new().stroke(Stroke::new(1.0, LINE)).inner_margin(Margin::same(10)).show(ui, |ui| {
                        egui::ScrollArea::vertical().max_height(240.0).show(ui, |ui| {
                            let mut text = script.clone();
                            ui.add(egui::TextEdit::multiline(&mut text).code_editor().interactive(false).frame(egui::Frame::NONE).desired_width(f32::INFINITY));
                        });
                    });
                }
            }
            ui.add_space(18.0);
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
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
        if run {
            let p = self.pending_fix.take().unwrap();
            let (tx, rx) = mpsc::channel();
            let ctx2 = ctx.clone();
            let name = p.check.name.clone();
            std::thread::spawn(move || {
                let _ = tx.send(fix::run(&p.check, &p.plan));
                ctx2.request_repaint();
            });
            self.fixing = Some((name, rx));
            self.message = Some("Running fix…".into());
        } else if close {
            self.pending_fix = None;
        }
    }
}

impl eframe::App for App {
    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        let ctx = ui.ctx().clone();
        self.poll(&ctx);
        egui::CentralPanel::default().frame(egui::Frame::new().fill(BG).inner_margin(Margin::symmetric(28, 18))).show(ui, |ui| {
            self.header(ui);
            separator(ui);
            if let Some(msg) = self.message.clone() {
                ui.horizontal(|ui| {
                    ui.label(RichText::new(msg).color(FG));
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        if text_button(ui, "×").clicked() {
                            self.message = None;
                        }
                    });
                });
                ui.add_space(8.0);
            }
            if let Err(e) = &self.cfg {
                ui.label(RichText::new(format!("checks.toml: {e}")).color(SIGNAL));
                ui.add_space(8.0);
            }
            match self.tab {
                Tab::Log => self.log_page(ui),
                tab => {
                    egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
                        ui.set_width(ui.available_width() - 14.0);
                        match tab {
                            Tab::Checks => self.checks_page(ui),
                            Tab::Findings => self.findings_page(ui),
                            _ => self.settings_page(ui),
                        }
                    });
                }
            }
        });
        self.fix_dialog(&ctx);
    }
}

trait UnderlineIf {
    fn underline_if(self, on: bool) -> Self;
}

impl UnderlineIf for RichText {
    fn underline_if(self, on: bool) -> Self { if on { self.underline() } else { self } }
}

fn separator(ui: &mut egui::Ui) {
    ui.add_space(8.0);
    let (r, _) = ui.allocate_exact_size(Vec2::new(ui.available_width(), 1.0), Sense::hover());
    ui.painter().rect_filled(r, CornerRadius::ZERO, LINE);
    ui.add_space(8.0);
}

fn group_heading(ui: &mut egui::Ui, text: &str) {
    ui.label(RichText::new(text.to_uppercase()).size(11.5).color(DIM).extra_letter_spacing(1.2));
    ui.add_space(2.0);
}

fn fixed(ui: &mut egui::Ui, w: f32, add: impl FnOnce(&mut egui::Ui)) {
    ui.allocate_ui_with_layout(Vec2::new(w, ROW_H), Layout::left_to_right(Align::Center), |ui| {
        ui.set_width(w);
        add(ui);
    });
}

fn tab_link(ui: &mut egui::Ui, tab: &mut Tab, value: Tab, label: &str) {
    let sel = *tab == value;
    let r = ui.add(egui::Label::new(RichText::new(label).color(if sel { FG } else { DIM })).sense(Sense::click()));
    if sel {
        let y = r.rect.bottom() + 3.0;
        ui.painter().line_segment([egui::pos2(r.rect.left(), y), egui::pos2(r.rect.right(), y)], Stroke::new(1.5, FG));
    }
    if r.clicked() {
        *tab = value;
    }
}

fn text_button(ui: &mut egui::Ui, label: &str) -> egui::Response {
    let r = ui.add(egui::Label::new(RichText::new(label).color(FG)).sense(Sense::click()));
    if r.hovered() {
        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
    }
    r
}

fn flat_button(label: &str, primary: bool) -> egui::Button<'_> {
    egui::Button::new(RichText::new(label).color(if primary { BG } else { FG }))
        .fill(if primary { FG } else { BG })
        .stroke(Stroke::new(1.0, if primary { FG } else { LINE }))
        .corner_radius(CornerRadius::same(2))
        .min_size(Vec2::new(72.0, 28.0))
}

fn setup_style(ctx: &egui::Context) {
    let mut fonts = egui::FontDefinitions::default();
    let windir = std::env::var("WINDIR").unwrap_or_else(|_| r"C:\Windows".into());
    let load = |f: &str| std::fs::read(format!(r"{windir}\Fonts\{f}")).ok();
    let mut add = |name: &str, bytes: Vec<u8>| {
        fonts.font_data.insert(name.into(), std::sync::Arc::new(egui::FontData::from_owned(bytes)));
    };
    let segoe = load("segoeui.ttf").map(|b| add("segoe", b)).is_some();
    let semi = load("seguisb.ttf").map(|b| add("segoe-semi", b)).is_some();
    let mono = load("CascadiaMono.ttf").or_else(|| load("consola.ttf")).map(|b| add("mono", b)).is_some();
    let sym = load("seguisym.ttf").map(|b| add("symbols", b)).is_some();

    let prop = fonts.families.entry(FontFamily::Proportional).or_default();
    if segoe {
        prop.insert(0, "segoe".into());
    }
    if sym {
        prop.push("symbols".into());
    }
    let prop = prop.clone();
    if mono {
        fonts.families.entry(FontFamily::Monospace).or_default().insert(0, "mono".into());
    }
    let mut semi_fam = if semi { vec!["segoe-semi".to_string()] } else { vec![] };
    semi_fam.extend(prop);
    fonts.families.insert(FontFamily::Name("semi".into()), semi_fam);
    ctx.set_fonts(fonts);

    let mut v = egui::Visuals::dark();
    v.panel_fill = BG;
    v.window_fill = BG;
    v.extreme_bg_color = BG;
    v.faint_bg_color = BG;
    v.override_text_color = Some(FG);
    v.hyperlink_color = FG;
    v.selection.bg_fill = Color32::from_rgb(70, 70, 70);
    v.selection.stroke = Stroke::new(1.0, FG);
    v.window_corner_radius = CornerRadius::ZERO;
    v.window_shadow = egui::Shadow::NONE;
    v.popup_shadow = egui::Shadow::NONE;
    for w in [&mut v.widgets.noninteractive, &mut v.widgets.inactive, &mut v.widgets.hovered, &mut v.widgets.active, &mut v.widgets.open] {
        w.corner_radius = CornerRadius::same(2);
        w.bg_fill = Color32::from_rgb(40, 40, 40);
        w.weak_bg_fill = BG;
        w.bg_stroke = Stroke::new(1.0, LINE);
        w.fg_stroke = Stroke::new(1.0, FG);
        w.expansion = 0.0;
    }
    v.widgets.hovered.bg_stroke = Stroke::new(1.0, DIM);
    v.widgets.hovered.weak_bg_fill = Color32::from_rgb(28, 28, 28);
    v.widgets.noninteractive.bg_stroke = Stroke::new(1.0, LINE);
    ctx.set_visuals(v);

    ctx.all_styles_mut(|s| {
        use egui::TextStyle::*;
        s.text_styles.insert(Body, FontId::proportional(14.0));
        s.text_styles.insert(Button, FontId::proportional(14.0));
        s.text_styles.insert(Small, FontId::proportional(12.0));
        s.text_styles.insert(Heading, semibold(16.0));
        s.text_styles.insert(Monospace, FontId::monospace(12.5));
        s.spacing.item_spacing = Vec2::new(8.0, 4.0);
        s.spacing.button_padding = Vec2::new(12.0, 4.0);
    });
}

const RUN_KEY: &str = r"Software\Microsoft\Windows\CurrentVersion\Run";
const RUN_NAME: &str = "SettingsWatchdog";

fn startup_entry_enabled() -> bool {
    checks::reg_read(&format!(r"HKCU\{RUN_KEY}"), RUN_NAME).is_some()
}

fn set_startup_entry(on: bool) -> Result<(), String> {
    use winreg::enums::*;
    let (key, _) = winreg::RegKey::predef(HKEY_CURRENT_USER).create_subkey(RUN_KEY).map_err(|e| e.to_string())?;
    if on {
        let exe = std::env::current_exe().map_err(|e| e.to_string())?;
        key.set_value(RUN_NAME, &format!("\"{}\"", exe.display())).map_err(|e| e.to_string())?;
        state::log("INFO", "Watchdog app set to start with Windows");
    } else {
        let _ = key.delete_value(RUN_NAME);
        state::log("INFO", "Watchdog app no longer starts with Windows");
    }
    Ok(())
}

pub fn run() {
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
    let _ = eframe::run_native(TITLE, options, Box::new(|cc| Ok(Box::new(App::new(&cc.egui_ctx)))));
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
