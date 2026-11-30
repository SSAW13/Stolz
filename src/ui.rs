use std::{
    path::PathBuf,
    sync::mpsc::{Receiver, Sender},
};

use chrono::{DateTime, Local, NaiveDate};
use eframe::egui::{
    self, Align, Button, Color32, ComboBox, Context, Frame, Id, Layout, Margin, Modal, RichText,
    ScrollArea, Sense, Stroke, TextEdit, Ui,
};

use uuid::Uuid;
use zeroize::Zeroizing;

use crate::{
    accounts::{EditAccount, MAX_LOGIN},
    board::{Action, Board, Result, Role, Status, Task, User},
    calendar::{self, Calendar, EventKind, Selection},
    i18n::{AppError, Language, Text},
    preferences::{Palette, Preferences, Theme},
    storage::Startup,
    worker::{self, Command, Update},
};

#[derive(Clone, Copy)]
struct Drag {
    task: u64,
    revision: u64,
}

#[derive(Clone, Copy)]
enum AfterSave {
    Board,
    Create,
    Comment,
    Deadline,
    Reminder,
}

#[derive(Default)]
struct Draft {
    title: String,
    description: String,
    assignee: Option<String>,
    deadline: String,
}

struct AccountDraft {
    revision: [u8; 24],
    id: Option<String>,
    name: String,
    role: Role,
    login: Zeroizing<String>,
    confirm_remove: bool,
}

struct DeadlineDraft {
    revision: u64,
    date: String,
}

pub struct App {
    commands: Sender<Command>,
    inbox: Receiver<Update>,
    latest: Option<Update>,
    login_input: Zeroizing<String>,
    setup_name: String,
    confirmed_reset: bool,
    manage_users: bool,
    account_draft: Option<AccountDraft>,
    account_pending: bool,
    session_pending: bool,
    pending: Option<AfterSave>,
    error: Option<AppError>,
    search: String,
    mine: bool,
    selected: Option<u64>,
    deadline: Option<DeadlineDraft>,
    calendar: Option<Calendar>,
    settings_open: bool,
    preferences: Preferences,
    settings_error: Option<AppError>,
    create: bool,
    draft: Draft,
    comment: String,
}

impl App {
    pub fn new(ctx: Context, root: Result<PathBuf>, preferences: Preferences) -> Self {
        preferences.install(&ctx);
        let (commands, inbox) = worker::start(ctx, root);
        Self {
            commands,
            inbox,
            latest: None,
            login_input: Zeroizing::new(String::new()),
            setup_name: String::new(),
            confirmed_reset: false,
            manage_users: false,
            account_draft: None,
            account_pending: false,
            session_pending: false,
            pending: None,
            error: None,
            search: String::new(),
            mine: false,
            selected: None,
            deadline: None,
            calendar: None,
            settings_open: false,
            preferences,
            settings_error: None,
            create: false,
            draft: Draft::default(),
            comment: String::new(),
        }
    }

    fn change_session(&mut self, command: Command) {
        if self.commands.send(command).is_err() {
            self.error = Some(Text::RestartSignIn.into());
            return;
        }
        self.session_pending = true;
        self.error = None;
        self.search.clear();
        self.mine = false;
        self.selected = None;
        self.deadline = None;
        self.calendar = None;
        self.settings_open = false;
        self.manage_users = false;
        self.account_draft = None;
        self.create = false;
        self.draft = Draft::default();
        self.comment.clear();
    }

    fn sign_in_form(&mut self, ui: &mut Ui, update: Option<&Update>) {
        let language = self.preferences.language;
        let tr = |key: Text| key.get(language);
        let palette = self.preferences.theme.palette();
        Frame::new()
            .fill(palette.surface)
            .stroke(Stroke::new(1.0_f32, palette.border))
            .corner_radius(12)
            .inner_margin(20)
            .show(ui, |ui| {
                ui.set_width(360.0);
                let startup = match update.map(|update| &update.startup) {
                    Some(Ok(startup)) => *startup,
                    Some(Err(error)) => {
                        ui.label(RichText::new(error.localized(language)).color(palette.danger));
                        if ui.button(tr(Text::Retry)).clicked() {
                            let _ = self.commands.send(Command::Refresh);
                        }
                        self.settings_button(ui);
                        return;
                    }
                    None => {
                        ui.label(tr(Text::CheckingFolder));
                        self.settings_button(ui);
                        return;
                    }
                };
                let setup = startup != Startup::Ready;
                let title = if setup {
                    tr(Text::BoardSetup)
                } else {
                    tr(Text::SignInTitle)
                };
                ui.label(RichText::new(title).size(24.0).strong());
                if setup {
                    if startup == Startup::Legacy {
                        ui.label(tr(Text::Migration));
                    }
                    ui.label(tr(Text::LeadName));
                    ui.add_enabled(
                        !self.session_pending,
                        TextEdit::singleline(&mut self.setup_name)
                            .char_limit(100)
                            .desired_width(f32::INFINITY),
                    );
                }
                ui.label(tr(Text::SecretLogin));
                let input = ui.add_enabled(
                    !self.session_pending,
                    TextEdit::singleline(&mut *self.login_input)
                        .password(!setup)
                        .id(Id::new("board-login"))
                        .char_limit(MAX_LOGIN)
                        .desired_width(f32::INFINITY),
                );
                clear_login_history(ui, input.id);
                self.settings_button(ui);
                if setup {
                    ui.label(tr(Text::KeepLogin));
                    if ui
                        .add_enabled(!self.session_pending, Button::new(tr(Text::Generate)))
                        .clicked()
                    {
                        self.login_input = random_login();
                    }
                }
                let reset_required = startup == (Startup::New { reset: true });
                if reset_required {
                    ui.add_enabled(
                        !self.session_pending,
                        egui::Checkbox::new(&mut self.confirmed_reset, tr(Text::ConfirmReset)),
                    );
                }
                let enter = (input.has_focus() || input.lost_focus())
                    && ui.input(|input| input.key_pressed(egui::Key::Enter));
                let ready = !self.session_pending
                    && !self.login_input.trim().is_empty()
                    && (!setup || !self.setup_name.trim().is_empty())
                    && (!reset_required || self.confirmed_reset);
                let label = if setup {
                    tr(Text::CreateLead)
                } else {
                    tr(Text::SignIn)
                };
                let clicked = ui.add_enabled(ready, primary(palette, label)).clicked();
                if ready && (clicked || (enter && !setup)) {
                    let secret = std::mem::take(&mut self.login_input);
                    if setup {
                        self.change_session(Command::Setup {
                            startup,
                            name: self.setup_name.clone(),
                            secret,
                            confirmed_reset: reset_required && self.confirmed_reset,
                        });
                    } else {
                        self.change_session(Command::SignIn(secret));
                    }
                }
                if self.session_pending {
                    ui.label(RichText::new(tr(Text::PleaseWait)).color(palette.muted));
                } else if let Some(error) = &self.error {
                    ui.label(RichText::new(error.localized(language)).color(palette.danger));
                }
            });
    }

    fn save(&mut self, action: Action, after: AfterSave) {
        if self.pending.is_some() {
            return;
        }
        self.error = None;
        if self.commands.send(Command::Save(action)).is_ok() {
            self.pending = Some(after);
        } else {
            self.error = Some(Text::ConnectionLost.into());
        }
    }

    fn receive(&mut self) {
        while let Ok(mut update) = self.inbox.try_recv() {
            if update.session_changed {
                self.session_pending = false;
            }
            if self
                .latest
                .as_ref()
                .and_then(|previous| previous.startup.as_ref().ok())
                != update.startup.as_ref().ok()
            {
                self.confirmed_reset = false;
            }
            if update.account.is_none() {
                self.calendar = None;
                self.selected = None;
                self.deadline = None;
                if let Err(error) = &update.users {
                    self.error = Some(error.clone());
                }
            } else if self
                .latest
                .as_ref()
                .is_some_and(|previous| previous.account.is_none())
            {
                self.error = None;
            }
            let actor = update
                .users
                .as_ref()
                .ok()
                .and_then(|users| users.get(update.account.as_ref()?));
            if !actor.is_some_and(|user| user.role == Role::Lead) {
                self.manage_users = false;
                self.account_draft = None;
            }
            if let Some(result) = update.account_saved.take() {
                self.account_pending = false;
                match result {
                    Ok(()) => self.account_draft = None,
                    Err(error) => self.error = Some(error),
                }
            }
            if let Some(result) = update.saved.take() {
                let after = self.pending.take();
                match result {
                    Ok(()) => match after {
                        Some(AfterSave::Create) => {
                            self.create = false;
                            self.draft = Draft::default();
                        }
                        Some(AfterSave::Comment) => self.comment.clear(),
                        Some(AfterSave::Deadline) => self.deadline = None,
                        Some(AfterSave::Reminder) => {
                            if let Some(calendar) = &mut self.calendar {
                                calendar.reminder_saved();
                            }
                        }
                        _ => {}
                    },
                    Err(e) => self.error = Some(e),
                }
            }
            self.latest = Some(update);
        }
    }

    fn header(
        &mut self,
        ui: &mut Ui,
        user: Option<&User>,
        update: Option<&Update>,
        today: NaiveDate,
    ) {
        let language = self.preferences.language;
        let tr = |key: Text| key.get(language);
        let palette = self.preferences.theme.palette();
        Frame::new()
            .inner_margin(Margin::symmetric(24, 14))
            .fill(palette.surface)
            .show(ui, |ui| {
                let compact = ui.available_width() < 1080.0;
                ui.allocate_ui_with_layout(
                    egui::vec2(ui.available_width(), 61.0),
                    Layout::left_to_right(Align::Center),
                    |ui| {
                        let (rect, _) =
                            ui.allocate_exact_size(egui::vec2(36.0, 36.0), Sense::hover());
                        ui.painter().rect_filled(rect, 10, palette.accent);
                        for (x, height) in [(9.0, 12.0), (16.0, 18.0), (23.0, 9.0)] {
                            let start = rect.min + egui::vec2(x, 9.0);
                            ui.painter().rect_filled(
                                egui::Rect::from_min_size(start, egui::vec2(4.0, height)),
                                1,
                                palette.on_accent,
                            );
                        }
                        ui.label(RichText::new(tr(Text::AppName)).size(20.0).strong());
                        if let (Some(update), Some(user)) = (update, user) {
                            let width = if compact { 280.0 } else { 310.0 };
                            self.upcoming_widget(ui, &update.board, &user.id, today, width);
                        }
                        let available = ui.available_width();
                        ui.allocate_ui_with_layout(
                            egui::vec2(available, 61.0),
                            Layout::right_to_left(Align::Center),
                            |ui| {
                                if let Some(user) = user {
                                    self.settings_button(ui);
                                    ui.allocate_ui_with_layout(
                                        egui::vec2(155.0, 36.0),
                                        Layout::top_down(Align::Min),
                                        |ui| {
                                            ui.add(
                                                egui::Label::new(
                                                    RichText::new(&user.name).size(14.0).strong(),
                                                )
                                                .truncate(),
                                            )
                                            .on_hover_text(&user.name);
                                            ui.label(
                                                RichText::new(user.role.label(language))
                                                    .size(12.0)
                                                    .color(palette.muted),
                                            );
                                        },
                                    );
                                    if !compact {
                                        ui.add_space(12.0);
                                        self.session_controls(ui, user, update, today);
                                    }
                                }
                            },
                        );
                    },
                );
                if compact && let Some(user) = user {
                    ui.horizontal_wrapped(|ui| self.session_controls(ui, user, update, today));
                }
            });
    }

    fn session_controls(
        &mut self,
        ui: &mut Ui,
        user: &User,
        update: Option<&Update>,
        today: NaiveDate,
    ) {
        let language = self.preferences.language;
        let tr = |key: Text| key.get(language);
        let palette = self.preferences.theme.palette();

        if ui
            .add_enabled(self.pending.is_none(), Button::new(tr(Text::SignOut)))
            .clicked()
        {
            self.login_input = Zeroizing::default();
            self.change_session(Command::SignOut);
        }
        if user.role == Role::Lead
            && ui
                .add_enabled(self.pending.is_none(), Button::new(tr(Text::Users)))
                .clicked()
        {
            self.error = None;
            self.manage_users = true;
            self.account_draft = None;
        }
        if ui.button(tr(Text::Calendar)).clicked() {
            self.open_calendar(today);
        }
        if ui.button(tr(Text::Refresh)).clicked() {
            let _ = self.commands.send(Command::Refresh);
        }
        let (label, color) = if update.is_some_and(|update| update.sync_error.is_none()) {
            (tr(Text::Connected), palette.success)
        } else {
            (tr(Text::Disconnected), palette.danger)
        };
        ui.label(RichText::new(label).size(12.0).color(color))
            .on_hover_text(label);
    }

    fn upcoming_widget(
        &mut self,
        ui: &mut Ui,
        board: &Board,
        user: &str,
        today: NaiveDate,
        width: f32,
    ) {
        let language = self.preferences.language;
        let tr = |key: Text| key.get(language);
        let palette = self.preferences.theme.palette();
        ui.allocate_ui_with_layout(
            egui::vec2(width, 59.0),
            Layout::top_down(Align::Min),
            |ui| {
                ui.spacing_mut().item_spacing.y = 2.0;
                ui.label(RichText::new(tr(Text::Upcoming)).size(12.0).strong());
                let events = calendar::upcoming(board, user, today);
                if events.is_empty() {
                    ui.label(
                        RichText::new(tr(Text::NoUpcoming))
                            .size(12.0)
                            .color(palette.muted),
                    );
                    return;
                }
                ScrollArea::vertical()
                    .id_salt("upcoming-events")
                    .max_height(39.0)
                    .auto_shrink([false, true])
                    .show_rows(ui, 17.0, events.len(), |ui, range| {
                        for event in &events[range] {
                            let background = if event.date == today {
                                palette.today
                            } else {
                                Color32::TRANSPARENT
                            };
                            Frame::new()
                                .fill(background)
                                .corner_radius(4)
                                .inner_margin(Margin::symmetric(4, 0))
                                .show(ui, |ui| {
                                    ui.set_min_size(egui::vec2(ui.available_width(), 17.0));
                                    ui.horizontal(|ui| {
                                        let date = calendar::display_date(event.date, language);
                                        let remaining =
                                            calendar::remaining(event.date, today, language);
                                        let (summary, title) = match event.kind {
                                            EventKind::Task(task) => (
                                                format!("{date} · {remaining}"),
                                                format!("#{:03} {}", task.id, task.title),
                                            ),
                                            EventKind::Reminder(reminder, time) => (
                                                format!(
                                                    "{date} {} · {remaining}",
                                                    time.format("%H:%M")
                                                ),
                                                reminder.text.clone(),
                                            ),
                                        };
                                        ui.label(RichText::new(summary).size(11.0).color(
                                            if event.date < today {
                                                palette.danger
                                            } else {
                                                palette.muted
                                            },
                                        ));
                                        if ui
                                            .add(
                                                egui::Label::new(
                                                    RichText::new(&title)
                                                        .size(12.0)
                                                        .color(palette.accent),
                                                )
                                                .truncate()
                                                .sense(Sense::click()),
                                            )
                                            .on_hover_text(&title)
                                            .clicked()
                                        {
                                            match event.kind {
                                                EventKind::Task(task) => self.open_task(task.id),
                                                EventKind::Reminder(..) => {
                                                    self.open_calendar(event.date)
                                                }
                                            }
                                        }
                                    });
                                });
                        }
                    });
            },
        );
    }

    fn settings_button(&mut self, ui: &mut Ui) {
        let language = self.preferences.language;
        let tr = |key: Text| key.get(language);
        let palette = self.preferences.theme.palette();
        if ui
            .add_sized(
                [26.0, 26.0],
                Button::new(RichText::new("⚙").size(17.0))
                    .corner_radius(7)
                    .stroke(Stroke::new(1.0_f32, palette.border)),
            )
            .on_hover_text(tr(Text::Settings))
            .clicked()
        {
            self.settings_open = true;
        }
    }

    fn settings_modal(&mut self, ctx: &Context) {
        let language = self.preferences.language;
        let tr = |key: Text| key.get(language);
        let palette = self.preferences.theme.palette();
        let mut preferences = self.preferences;
        let response = modal(ctx, "settings").show(ctx, |ui| {
            ui.set_min_width(310.0);
            ui.heading(tr(Text::Settings));
            ui.add_space(6.0);
            ui.strong(tr(Text::Theme));
            ui.horizontal_wrapped(|ui| {
                for theme in Theme::ALL {
                    ui.selectable_value(&mut preferences.theme, theme, theme.name(language));
                }
            });

            ui.add_space(8.0);
            ui.strong(tr(Text::Language));
            ComboBox::from_id_salt("app-language")
                .selected_text(preferences.language.name())
                .show_ui(ui, |ui| {
                    for choice in Language::ALL {
                        ui.selectable_value(&mut preferences.language, choice, choice.name());
                    }
                });
            if let Some(error) = &self.settings_error {
                ui.label(RichText::new(error.localized(language)).color(palette.danger));
            }

            ui.separator();
            ui.strong(tr(Text::Creator));
            ui.label(tr(Text::CreatedBy));
            ui.hyperlink_to(
                tr(Text::ProjectGitHub),
                "https://github.com/SSAW13/local-kanban/tree/master",
            );
            ui.button(tr(Text::Close)).clicked()
        });
        if self.preferences != preferences {
            self.preferences = preferences;
            preferences.install(ctx);
            ctx.send_viewport_cmd(egui::ViewportCommand::Title(
                Text::AppTitle.get(preferences.language).to_owned(),
            ));
            self.settings_error = preferences
                .save()
                .err()
                .map(|error| Text::PrefsSave.with(&[&error]));
            ctx.request_repaint();
        }
        if response.inner || response.should_close() {
            self.settings_open = false;
        }
    }

    fn open_task(&mut self, id: u64) {
        self.calendar = None;
        self.selected = Some(id);
        self.deadline = None;
        self.comment.clear();
        self.error = None;
    }

    fn open_calendar(&mut self, date: NaiveDate) {
        self.selected = None;
        self.deadline = None;
        self.calendar = Some(Calendar::new(date));
        self.error = None;
    }

    fn calendar_modal(&mut self, ctx: &Context, update: &Update, actor: &User, today: NaiveDate) {
        let language = self.preferences.language;
        let tr = |key: Text| key.get(language);
        let busy = self.pending.is_some();
        let can_save = !busy && update.sync_error.is_none();
        let users = update.users.as_ref().expect("User list is loaded");
        let response = modal(ctx, "team-calendar").show(ctx, |ui| {
            ui.set_width(486.0);
            let selection = ScrollArea::vertical()
                .id_salt("calendar-body")
                .max_height((ctx.content_rect().height() - 114.0).max(220.0))
                .show(ui, |ui| {
                    self.calendar.as_mut().and_then(|calendar| {
                        calendar.show(ui, &update.board, actor, users, today, can_save)
                    })
                })
                .inner;
            self.message(ui, update);
            let close = ui
                .add_enabled(!busy, Button::new(tr(Text::Close)))
                .clicked();
            (selection, close)
        });
        let close = response.should_close();
        let (selection, clicked_close) = response.inner;
        match selection {
            Some(Selection::OpenTask(id)) => self.open_task(id),
            Some(Selection::Save(action)) => {
                let after = if matches!(
                    &action,
                    Action::AddReminder { .. } | Action::ScheduleReminder { .. }
                ) {
                    AfterSave::Reminder
                } else {
                    AfterSave::Board
                };
                self.save(action, after);
            }
            None if !busy && (close || clicked_close) => {
                self.calendar = None;
                self.error = None;
            }
            None => {}
        }
    }

    fn board(
        &mut self,
        ui: &mut Ui,
        board: &Board,
        update: &Update,
        actor: &User,
        now: DateTime<Local>,
    ) {
        let language = self.preferences.language;
        let tr = |key: Text| key.get(language);
        let palette = self.preferences.theme.palette();
        ui.horizontal(|ui| {
            ui.vertical(|ui| {
                ui.label(RichText::new(tr(Text::TeamBoard)).size(34.0).strong());
                let active = board
                    .tasks
                    .values()
                    .filter(|task| matches!(task.status, Status::Doing | Status::Review))
                    .count();
                ui.label(
                    RichText::new(
                        Text::TaskTotals.format(language, &[&board.tasks.len(), &active]),
                    )
                    .size(14.0)
                    .color(palette.muted),
                );
            });
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if actor.role == Role::Lead
                    && ui
                        .add_enabled(self.pending.is_none(), primary(palette, tr(Text::AddTask)))
                        .clicked()
                {
                    self.create = true;
                    self.error = None;
                }
            });
        });
        if let Some((id, reminder)) = calendar::next_due(board, &actor.id, now.timestamp()) {
            ui.horizontal_wrapped(|ui| {
                ui.label(
                    RichText::new(Text::ReminderAlert.format(language, &[&reminder.text]))
                        .strong()
                        .color(palette.accent),
                );
                if let Some(time) = calendar::local_time(reminder.at)
                    && ui.link(tr(Text::InCalendar)).clicked()
                {
                    self.open_calendar(time.date_naive());
                }
                if ui
                    .add_enabled(
                        self.pending.is_none() && update.sync_error.is_none(),
                        Button::new(tr(Text::Acknowledge)),
                    )
                    .clicked()
                {
                    self.save(Action::AcknowledgeReminder { id }, AfterSave::Board);
                }
            });
        }
        ui.add_space(13.0);
        ui.horizontal(|ui| {
            ui.add(
                TextEdit::singleline(&mut self.search)
                    .hint_text(tr(Text::TaskSearch))
                    .desired_width(280.0),
            );
            ui.selectable_value(&mut self.mine, false, tr(Text::AllTasks));
            ui.selectable_value(&mut self.mine, true, tr(Text::MyTasks));
        });
        if let Some(error) = update.sync_error.as_ref().or(self.error.as_ref()) {
            ui.label(RichText::new(error.localized(language)).color(palette.danger));
        }
        ui.add_space(9.0);

        let users = update
            .users
            .as_ref()
            .expect("The active user has a loaded board");
        let search = self.search.trim().to_lowercase();
        let matches = |task: &Task| {
            (!self.mine || task.assignee.as_deref() == Some(&actor.id))
                && (search.is_empty()
                    || task.title.to_lowercase().contains(&search)
                    || task.description.to_lowercase().contains(&search)
                    || format!("#{}", task.id).contains(&search)
                    || assignee_name(task, update, language)
                        .to_lowercase()
                        .contains(&search))
        };
        let mut visible: [Vec<&Task>; 5] = Default::default();
        for task in board.tasks.values().rev().filter(|task| matches(task)) {
            visible[task.status as usize].push(task);
        }
        let paint_height = (ui.available_height() - 12.0).max(220.0);
        let column_width = ((ui.available_width() - 4.0 * 12.0 - 8.0) / 5.0)
            .floor()
            .max(190.0);
        let mut opened = None;
        let mut moved = None;
        let allow_write = update.sync_error.is_none() && self.pending.is_none();
        ScrollArea::both()
            .auto_shrink([false, false])
            .show(ui, |ui| {
                ui.spacing_mut().item_spacing.x = 12.0;
                ui.horizontal_top(|ui| {
                    for (i, status) in Status::ALL.iter().copied().enumerate() {
                        let drag = egui::DragAndDrop::payload::<Drag>(ui.ctx());
                        let accepts = drag.as_ref().is_some_and(|drag| {
                            allow_write
                                && board.tasks.get(&drag.task).is_some_and(|task| {
                                    task.revision == drag.revision && task.can_move(actor, status)
                                })
                        });
                        let area = Frame::new()
                            .fill(if accepts {
                                palette.selection
                            } else {
                                palette.background
                            })
                            .stroke(Stroke::new(
                                1.0_f32,
                                if accepts {
                                    palette.accent
                                } else {
                                    palette.border
                                },
                            ))
                            .corner_radius(12)
                            .inner_margin(10)
                            .show(ui, |ui| {
                                ui.with_layout(Layout::top_down(Align::Min), |ui| {
                                    ui.set_width(column_width - 22.0);
                                    ui.set_min_height(paint_height - 22.0);
                                    let (tint, ink) = palette.status(status);
                                    Frame::new()
                                        .fill(tint)
                                        .inner_margin(Margin::symmetric(8, 8))
                                        .corner_radius(7)
                                        .show(ui, |ui| {
                                            ui.set_width(column_width - 38.0);
                                            ui.horizontal(|ui| {
                                                ui.label(
                                                    RichText::new(status.label(language))
                                                        .color(ink)
                                                        .strong()
                                                        .size(13.0),
                                                );
                                                ui.with_layout(
                                                    Layout::right_to_left(Align::Center),
                                                    |ui| {
                                                        ui.label(
                                                            RichText::new(
                                                                visible[i].len().to_string(),
                                                            )
                                                            .color(ink)
                                                            .strong(),
                                                        );
                                                    },
                                                );
                                            });
                                        });
                                    ui.add_space(3.0);
                                    if visible[i].is_empty() {
                                        ui.add_space(7.0);
                                        ui.label(
                                            RichText::new(tr(Text::NoTasks))
                                                .size(13.0)
                                                .color(palette.muted),
                                        );
                                    }
                                    ui.spacing_mut().item_spacing.x = 6.0;
                                    for task in &visible[i] {
                                        let draggable = allow_write
                                            && [-1, 1].iter().any(|&direction| {
                                                status.neighbor(direction).is_some_and(|target| {
                                                    task.can_move(actor, target)
                                                })
                                            });
                                        if card(ui, task, users, column_width - 22.0, draggable) {
                                            opened = Some(task.id);
                                        }
                                    }
                                });
                            })
                            .response;
                        if accepts && let Some(drag) = area.dnd_release_payload::<Drag>() {
                            moved = Some(Action::Move {
                                task: drag.task,
                                revision: drag.revision,
                                to: status,
                            });
                        }
                    }
                });
            });
        if let Some(task) = opened {
            self.open_task(task);
        }
        if let Some(action) = moved {
            self.save(action, AfterSave::Board);
        }
    }

    fn create_modal(&mut self, ctx: &Context, update: &Update, actor: &User) {
        let language = self.preferences.language;
        let tr = |key: Text| key.get(language);
        let palette = self.preferences.theme.palette();
        let busy = self.pending.is_some();
        let can_save = !busy && actor.role == Role::Lead && update.sync_error.is_none();
        let response = modal(ctx, "new-task").show(ctx, |ui| {
            ui.set_width(480.0);
            ui.label(RichText::new(tr(Text::NewTask)).size(24.0).strong());
            ui.label(tr(Text::Title));
            ui.add_enabled(
                !busy,
                TextEdit::singleline(&mut self.draft.title)
                    .char_limit(140)
                    .desired_width(f32::INFINITY),
            );
            ui.label(tr(Text::Description));
            ui.add_enabled(
                !busy,
                TextEdit::multiline(&mut self.draft.description)
                    .char_limit(6000)
                    .desired_rows(5)
                    .desired_width(f32::INFINITY),
            );
            ui.label(tr(Text::Assignee));
            let users = update.users.as_ref().expect("User list is loaded");
            ui.add_enabled_ui(!busy, |ui| {
                ComboBox::from_id_salt("create-assignee")
                    .width(240.0)
                    .selected_text(
                        self.draft
                            .assignee
                            .as_ref()
                            .map(|login| user_name(login, users))
                            .unwrap_or(tr(Text::Unassigned)),
                    )
                    .show_ui(ui, |ui| {
                        ui.selectable_value(&mut self.draft.assignee, None, tr(Text::Unassigned));
                        for user in users.values() {
                            ui.selectable_value(
                                &mut self.draft.assignee,
                                Some(user.id.clone()),
                                &user.name,
                            );
                        }
                    });
            });
            ui.label(tr(Text::OptionalDeadline));
            ui.add_enabled(
                !busy,
                TextEdit::singleline(&mut self.draft.deadline)
                    .char_limit(10)
                    .hint_text(tr(Text::DateHint))
                    .desired_width(145.0),
            );
            let deadline = calendar::parse_deadline(&self.draft.deadline, language);
            if let Err(error) = &deadline {
                ui.label(RichText::new(error.localized(language)).color(palette.danger));
            }
            let status = if self.draft.assignee.is_some() {
                Status::Assigned
            } else {
                Status::Idea
            };
            ui.label(
                RichText::new(Text::InitialColumn.format(language, &[&status.label(language)]))
                    .size(13.0)
                    .color(palette.muted),
            );
            self.message(ui, update);
            ui.horizontal(|ui| {
                if ui
                    .add_enabled(
                        can_save && !self.draft.title.trim().is_empty() && deadline.is_ok(),
                        primary(palette, tr(Text::CreateTask)),
                    )
                    .clicked()
                    && let Ok(deadline) = deadline
                {
                    self.save(
                        Action::Create {
                            title: self.draft.title.trim().into(),
                            description: self.draft.description.trim().into(),
                            assignee: self.draft.assignee.clone(),
                            deadline,
                        },
                        AfterSave::Create,
                    );
                }
                ui.add_enabled(!busy, Button::new(tr(Text::Close)))
                    .clicked()
            })
            .inner
        });
        if !busy && (response.inner || response.should_close()) {
            self.create = false;
            self.error = None;
        }
    }

    fn task_modal(&mut self, ctx: &Context, task: &Task, update: &Update, actor: &User) {
        let language = self.preferences.language;
        let tr = |key: Text| key.get(language);
        let palette = self.preferences.theme.palette();
        let busy = self.pending.is_some();
        let can_save = !busy && update.sync_error.is_none();
        let users = update.users.as_ref().expect("User list is loaded");
        let response = modal(ctx, "task-details").show(ctx, |ui| {
            ui.set_width(525.0);
            ui.horizontal(|ui| {
                ui.label(
                    RichText::new(format!("#{:03}", task.id))
                        .strong()
                        .color(palette.accent),
                );
                ui.label(
                    RichText::new(task.status.label(language))
                        .strong()
                        .color(palette.status(task.status).1),
                );
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    ui.label(
                        RichText::new(date(task.time, language))
                            .color(palette.muted)
                            .size(12.0),
                    );
                });
            });
            ui.label(RichText::new(&task.title).size(23.0).strong());
            ui.label(
                RichText::new(Text::TaskAuthor.format(language, &[&task.author]))
                    .color(palette.muted),
            );
            if !task.description.is_empty() {
                ScrollArea::vertical()
                    .id_salt("description")
                    .max_height(118.0)
                    .show(ui, |ui| {
                        ui.add(egui::Label::new(&task.description).selectable(true).wrap());
                    });
            }
            ui.separator();
            self.task_deadline(ui, task, actor, can_save);
            let mut destination = None;
            ui.horizontal_wrapped(|ui| {
                ui.label(RichText::new(tr(Text::Assignee)).strong());
                let eligible: Vec<_> = users
                    .values()
                    .filter(|candidate| task.can_assign(actor, candidate, users))
                    .collect();
                if eligible.is_empty() {
                    ui.label(assignee_name(task, update, language));
                } else {
                    ui.add_enabled_ui(can_save, |ui| {
                        ComboBox::from_id_salt(("assign", task.id))
                            .width(150.0)
                            .selected_text(assignee_name(task, update, language))
                            .show_ui(ui, |ui| {
                                for candidate in eligible {
                                    if ui.selectable_label(false, &candidate.name).clicked() {
                                        destination = Some(Action::Assign {
                                            task: task.id,
                                            revision: task.revision,
                                            assignee: candidate.id.clone(),
                                        });
                                    }
                                }
                            });
                    });
                }
            });
            ui.horizontal_wrapped(|ui| {
                let destinations = [-1, 1]
                    .into_iter()
                    .filter_map(|delta| task.status.neighbor(delta))
                    .filter(|&to| task.can_move(actor, to));
                for to in destinations {
                    if ui
                        .add_enabled(can_save, Button::new(to.label(language)))
                        .clicked()
                    {
                        destination = Some(Action::Move {
                            task: task.id,
                            revision: task.revision,
                            to,
                        });
                    }
                }
            });
            if let Some(action) = destination {
                self.save(action, AfterSave::Board);
            }
            ui.separator();
            ui.label(
                RichText::new(Text::Comments.format(language, &[&task.comments.len()]))
                    .size(16.0)
                    .strong(),
            );
            if task.comments.is_empty() {
                ui.label(RichText::new(tr(Text::NoComments)).color(palette.muted));
            } else {
                let limit = (ctx.content_rect().height() - 510.0).clamp(75.0, 200.0);
                ScrollArea::vertical()
                    .id_salt(("comments", task.id))
                    .max_height(limit)
                    .stick_to_bottom(true)
                    .show(ui, |ui| {
                        for comment in &task.comments {
                            ui.horizontal_wrapped(|ui| {
                                ui.label(RichText::new(&comment.author).strong());
                                ui.label(
                                    RichText::new(date(comment.time, language))
                                        .color(palette.muted)
                                        .size(12.0),
                                );
                            });
                            ui.add(egui::Label::new(&comment.text).selectable(true).wrap());
                            ui.add_space(5.0);
                        }
                    });
            }
            ui.add_enabled(
                !busy,
                TextEdit::multiline(&mut self.comment)
                    .char_limit(4000)
                    .desired_width(f32::INFINITY)
                    .desired_rows(2)
                    .hint_text(tr(Text::WriteComment)),
            );
            self.message(ui, update);
            ui.horizontal(|ui| {
                if ui
                    .add_enabled(
                        can_save && !self.comment.trim().is_empty(),
                        primary(palette, tr(Text::AddComment)),
                    )
                    .clicked()
                {
                    self.save(
                        Action::Comment {
                            task: task.id,
                            text: self.comment.trim().into(),
                        },
                        AfterSave::Comment,
                    );
                }
                ui.add_enabled(!busy, Button::new(tr(Text::Close)))
                    .clicked()
            })
            .inner
        });
        if !busy && (response.inner || response.should_close()) {
            self.selected = None;
            self.deadline = None;
            self.error = None;
        }
    }

    fn task_deadline(&mut self, ui: &mut Ui, task: &Task, actor: &User, can_save: bool) {
        let language = self.preferences.language;
        let tr = |key: Text| key.get(language);
        let palette = self.preferences.theme.palette();
        let mut action = None;
        ui.horizontal_wrapped(|ui| {
            ui.strong(tr(Text::Deadline));
            if actor.role == Role::Lead
                && let Some(draft) = &mut self.deadline
            {
                ui.add_enabled(
                    can_save,
                    TextEdit::singleline(&mut draft.date)
                        .char_limit(10)
                        .hint_text(tr(Text::DateHint))
                        .desired_width(145.0),
                );
                let deadline = calendar::parse_deadline(&draft.date, language);
                if ui
                    .add_enabled(
                        can_save && deadline.is_ok(),
                        Button::new(tr(Text::SaveDeadline)),
                    )
                    .clicked()
                    && let Ok(deadline) = deadline
                {
                    action = Some(Action::SetDeadline {
                        task: task.id,
                        revision: draft.revision,
                        deadline,
                    });
                }
                if ui
                    .add_enabled(can_save, Button::new(tr(Text::Cancel)))
                    .clicked()
                {
                    self.deadline = None;
                    self.error = None;
                }
                match deadline {
                    Err(error) => {
                        ui.label(RichText::new(error.localized(language)).color(palette.danger));
                    }
                    Ok(_) => {
                        ui.label(RichText::new(tr(Text::EmptyDeadline)).weak());
                    }
                }
            } else {
                ui.label(
                    task.deadline
                        .map(|date| calendar::display_date(date, language))
                        .unwrap_or_else(|| tr(Text::Unset).into()),
                );
                if actor.role == Role::Lead
                    && ui
                        .add_enabled(can_save, Button::new(tr(Text::Edit)))
                        .clicked()
                {
                    self.deadline = Some(DeadlineDraft {
                        revision: task.revision,
                        date: task
                            .deadline
                            .map(|date| calendar::display_date(date, language))
                            .unwrap_or_default(),
                    });
                }
            }
        });
        if let Some(action) = action {
            self.save(action, AfterSave::Deadline);
        }
    }

    fn users_modal(&mut self, ctx: &Context, update: &Update) {
        let language = self.preferences.language;
        let tr = |key: Text| key.get(language);
        let palette = self.preferences.theme.palette();
        let (Ok(users), Some(revision)) = (&update.users, update.accounts_revision) else {
            return;
        };
        let response = modal(ctx, "manage-users").show(ctx, |ui| {
            ui.set_width(465.0);
            ui.heading(tr(Text::Users));
            if let Some(draft) = &mut self.account_draft {
                ui.label(tr(Text::Name));
                ui.add_enabled(
                    !self.account_pending,
                    TextEdit::singleline(&mut draft.name)
                        .char_limit(100)
                        .desired_width(f32::INFINITY),
                );
                ui.add_enabled_ui(!self.account_pending, |ui| {
                    ComboBox::from_id_salt("manage-user-role")
                        .selected_text(draft.role.label(language))
                        .show_ui(ui, |ui| {
                            for role in [Role::Lead, Role::Assistant, Role::Developer] {
                                ui.selectable_value(&mut draft.role, role, role.label(language));
                            }
                        });
                });
                ui.label(tr(Text::NewLogin));
                let hint = if draft.id.is_some() {
                    tr(Text::EmptyLogin)
                } else {
                    tr(Text::EnterLogin)
                };
                let login_input = ui.add_enabled(
                    !self.account_pending,
                    TextEdit::singleline(&mut *draft.login)
                        .hint_text(hint)
                        .char_limit(MAX_LOGIN)
                        .desired_width(f32::INFINITY),
                );
                clear_login_history(ui, login_input.id);
                if ui
                    .add_enabled(!self.account_pending, Button::new(tr(Text::Generate)))
                    .clicked()
                {
                    draft.login = random_login();
                }
                if draft.id.is_some() {
                    ui.add_enabled(
                        !self.account_pending,
                        egui::Checkbox::new(
                            &mut draft.confirm_remove,
                            tr(Text::ConfirmAccountDeletion),
                        ),
                    );
                }

                let ready = !self.account_pending
                    && !draft.name.trim().is_empty()
                    && (draft.id.is_some() || !draft.login.trim().is_empty());
                let stale = draft.revision != revision;
                let mut command = None;
                let cancel = ui
                    .horizontal(|ui| {
                        if draft.confirm_remove {
                            if ui
                                .add_enabled(
                                    !stale && !self.account_pending,
                                    Button::new(tr(Text::Delete)),
                                )
                                .clicked()
                                && let Some(id) = &draft.id
                            {
                                command = Some(EditAccount::Remove(id.clone()));
                            }
                        } else if ui
                            .add_enabled(!stale && ready, primary(palette, tr(Text::Save)))
                            .clicked()
                        {
                            command = Some(EditAccount::Save {
                                id: draft.id.clone(),
                                name: draft.name.clone(),
                                role: draft.role,
                                login: Zeroizing::new(draft.login.to_string()),
                            });
                        }
                        ui.add_enabled(!self.account_pending, Button::new(tr(Text::Back)))
                            .clicked()
                    })
                    .inner;
                if stale {
                    ui.label(RichText::new(tr(Text::StaleUserEditor)).color(palette.danger));
                }
                if let Some(command) = command {
                    self.error = None;
                    self.account_pending = self
                        .commands
                        .send(Command::EditAccount(draft.revision, command))
                        .is_ok();
                    if !self.account_pending {
                        self.error = Some(Text::ChangeSendFailed.into());
                    }
                }
                if cancel {
                    self.account_draft = None;
                    self.error = None;
                }
            } else {
                let mut users: Vec<_> = users.values().collect();
                users.sort_by(|first, second| {
                    first.name.cmp(&second.name).then(first.id.cmp(&second.id))
                });
                ScrollArea::vertical().max_height(320.0).show(ui, |ui| {
                    for user in users {
                        ui.horizontal(|ui| {
                            if ui.button(&user.name).clicked() {
                                self.account_draft = Some(AccountDraft {
                                    revision,
                                    id: Some(user.id.clone()),
                                    name: user.name.clone(),
                                    role: user.role,
                                    login: Zeroizing::default(),
                                    confirm_remove: false,
                                });
                            }
                            ui.label(user.role.label(language));
                            if update.users_without_login.contains(&user.id) {
                                ui.label(RichText::new(tr(Text::NoLogin)).color(palette.muted));
                            }
                        });
                    }
                });
                if ui.button(tr(Text::AddUser)).clicked() {
                    self.account_draft = Some(AccountDraft {
                        revision,
                        id: None,
                        name: String::new(),
                        role: Role::Developer,
                        login: Zeroizing::default(),
                        confirm_remove: false,
                    });
                }
            }
            if let Some(error) = &self.error {
                ui.label(RichText::new(error.localized(language)).color(palette.danger));
            }
            if self.account_pending {
                ui.label(tr(Text::Saving));
            }
            ui.add_enabled(!self.account_pending, Button::new(tr(Text::Close)))
                .clicked()
        });
        if !self.account_pending && (response.inner || response.should_close()) {
            self.manage_users = false;
            self.account_draft = None;
            self.error = None;
        }
    }

    fn message(&self, ui: &mut Ui, update: &Update) {
        let language = self.preferences.language;
        let tr = |key: Text| key.get(language);
        let palette = self.preferences.theme.palette();
        if let Some(text) = self.error.as_ref().or(update.sync_error.as_ref()) {
            ui.label(RichText::new(text.localized(language)).color(palette.danger));
        }
        if self.pending.is_some() {
            ui.label(RichText::new(tr(Text::Saving)).color(palette.muted));
        }
    }
}

impl eframe::App for App {
    fn update(&mut self, ctx: &Context, _frame: &mut eframe::Frame) {
        let palette = self.preferences.theme.palette();
        self.receive();
        let now = Local::now();
        let today = now.date_naive();
        let latest = self.latest.take();
        let actor = latest.as_ref().and_then(|update| {
            if self.session_pending {
                return None;
            }
            update.users.as_ref().ok()?.get(update.account.as_deref()?)
        });
        egui::TopBottomPanel::top("header")
            .frame(Frame::new().fill(palette.surface))
            .show(ctx, |ui| {
                self.header(ui, actor, latest.as_ref(), today);
            });
        let actor = actor.filter(|_| !self.session_pending);
        egui::CentralPanel::default()
            .frame(
                Frame::new()
                    .fill(palette.background)
                    .inner_margin(Margin::symmetric(24, 20)),
            )
            .show(ctx, |ui| {
                if let (Some(update), Some(actor)) = (&latest, actor) {
                    self.board(ui, &update.board, update, actor, now);
                } else {
                    self.sign_in_form(ui, latest.as_ref());
                }
            });
        if self.settings_open {
            self.settings_modal(ctx);
        } else if let (Some(update), Some(actor)) = (&latest, actor) {
            if self.calendar.is_some() {
                self.calendar_modal(ctx, update, actor, today);
            } else if self.manage_users && actor.role == Role::Lead {
                self.users_modal(ctx, update);
            } else if self.create {
                self.create_modal(ctx, update, actor);
            } else if let Some(task) = self.selected.and_then(|id| update.board.tasks.get(&id)) {
                self.task_modal(ctx, task, update, actor);
            }
        }
        self.latest = latest;
    }
}

fn random_login() -> Zeroizing<String> {
    Zeroizing::new(Uuid::new_v4().simple().to_string())
}

fn clear_login_history(ui: &Ui, id: Id) {
    if let Some(mut state) = TextEdit::load_state(ui.ctx(), id) {
        state.clear_undoer();
        TextEdit::store_state(ui.ctx(), id, state);
    }
}

fn modal(ctx: &Context, id: &'static str) -> Modal {
    let palette = Preferences::current(ctx).theme.palette();
    Modal::new(Id::new(id)).frame(
        Frame::new()
            .fill(palette.surface)
            .corner_radius(14)
            .inner_margin(20)
            .stroke(Stroke::new(1.0_f32, palette.border)),
    )
}

fn primary(palette: Palette, label: &str) -> Button<'_> {
    Button::new(RichText::new(label).color(palette.on_accent).strong())
        .fill(palette.accent)
        .corner_radius(7)
}

fn date(timestamp: i64, language: Language) -> String {
    DateTime::from_timestamp(timestamp, 0)
        .map(|utc| {
            utc.with_timezone(&Local)
                .format(&format!("{} %H:%M", language.date_format()))
                .to_string()
        })
        .unwrap_or_default()
}

fn user_name<'a>(login: &'a str, users: &'a std::collections::BTreeMap<String, User>) -> &'a str {
    users.get(login).map_or(login, |user| user.name.as_str())
}

fn assignee_name<'a>(task: &'a Task, update: &'a Update, language: Language) -> &'a str {
    let tr = |key: Text| key.get(language);
    task.assignee
        .as_deref()
        .map(|login| user_name(login, update.users.as_ref().expect("User list is loaded")))
        .unwrap_or(tr(Text::Unassigned))
}

fn card(
    ui: &mut Ui,
    task: &Task,
    users: &std::collections::BTreeMap<String, User>,
    width: f32,
    draggable: bool,
) -> bool {
    let language = Preferences::current(ui.ctx()).language;
    let tr = |key: Text| key.get(language);
    let palette = Preferences::current(ui.ctx()).theme.palette();
    let surface = Frame::new()
        .fill(palette.surface)
        .stroke(Stroke::new(1.0_f32, palette.border))
        .corner_radius(8)
        .inner_margin(10)
        .show(ui, |ui| {
            ui.set_width(width - 22.0);
            ui.label(
                RichText::new(format!("#{:03}", task.id))
                    .size(11.0)
                    .color(palette.muted)
                    .strong(),
            );
            ui.add(egui::Label::new(RichText::new(&task.title).size(15.0).strong()).wrap());
            ui.label(
                RichText::new(
                    task.assignee
                        .as_deref()
                        .map(|login| user_name(login, users))
                        .unwrap_or(tr(Text::Unassigned)),
                )
                .size(12.0)
                .color(palette.muted),
            );
            if let Some(deadline) = task.deadline {
                ui.label(
                    RichText::new(
                        Text::DueBy
                            .format(language, &[&calendar::display_date(deadline, language)]),
                    )
                    .size(12.0)
                    .color(palette.muted),
                );
            }
            if !task.comments.is_empty() {
                ui.label(
                    RichText::new(Text::CommentCount.format(language, &[&task.comments.len()]))
                        .size(11.0)
                        .color(palette.muted),
                );
            }
        })
        .response;
    let sense = if draggable {
        Sense::click_and_drag()
    } else {
        Sense::click()
    };
    let response = ui
        .interact(surface.rect, Id::new(("task-card", task.id)), sense)
        .on_hover_cursor(egui::CursorIcon::PointingHand);
    if draggable {
        response.dnd_set_drag_payload(Drag {
            task: task.id,
            revision: task.revision,
        });
    }
    response.clicked()
}
