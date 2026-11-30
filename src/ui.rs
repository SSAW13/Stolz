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
    storage::Startup,
    worker::{self, Command, Update},
};

const BACKGROUND: Color32 = Color32::from_rgb(244, 245, 250);
const WHITE: Color32 = Color32::WHITE;
const INK: Color32 = Color32::from_rgb(29, 32, 51);
const MUTED: Color32 = Color32::from_rgb(91, 96, 116);
const BORDER: Color32 = Color32::from_rgb(221, 224, 235);
const ACCENT: Color32 = Color32::from_rgb(77, 63, 182);
const RED: Color32 = Color32::from_rgb(159, 43, 56);
const GREEN: Color32 = Color32::from_rgb(30, 109, 80);

pub fn configure(ctx: &Context) {
    let mut style = egui::Style {
        visuals: egui::Visuals::light(),
        ..Default::default()
    };
    style.visuals.override_text_color = Some(INK);
    style.visuals.panel_fill = BACKGROUND;
    style.visuals.window_fill = WHITE;
    style.visuals.extreme_bg_color = Color32::from_rgb(248, 249, 252);
    style.visuals.selection.bg_fill = Color32::from_rgb(221, 217, 250);
    style.spacing.button_padding = egui::vec2(11.0, 6.0);
    style.spacing.item_spacing = egui::vec2(8.0, 8.0);
    ctx.set_style(style);
}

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
    error: Option<String>,
    search: String,
    mine: bool,
    selected: Option<u64>,
    deadline: Option<DeadlineDraft>,
    calendar: Option<Calendar>,
    info_open: bool,
    create: bool,
    draft: Draft,
    comment: String,
}

impl App {
    pub fn new(ctx: Context, root: Result<PathBuf>) -> Self {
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
            info_open: false,
            create: false,
            draft: Draft::default(),
            comment: String::new(),
        }
    }

    fn change_session(&mut self, command: Command) {
        if self.commands.send(command).is_err() {
            self.error = Some("Перезапустите приложение и повторите вход.".into());
            return;
        }
        self.session_pending = true;
        self.error = None;
        self.search.clear();
        self.mine = false;
        self.selected = None;
        self.deadline = None;
        self.calendar = None;
        self.info_open = false;
        self.manage_users = false;
        self.account_draft = None;
        self.create = false;
        self.draft = Draft::default();
        self.comment.clear();
    }

    fn sign_in_form(&mut self, ui: &mut Ui, update: Option<&Update>) {
        Frame::new()
            .fill(WHITE)
            .stroke(Stroke::new(1.0_f32, BORDER))
            .corner_radius(12)
            .inner_margin(20)
            .show(ui, |ui| {
                ui.set_width(360.0);
                let startup = match update.map(|update| &update.startup) {
                    Some(Ok(startup)) => *startup,
                    Some(Err(error)) => {
                        ui.label(RichText::new(error).color(RED));
                        if ui.button("Повторить").clicked() {
                            let _ = self.commands.send(Command::Refresh);
                        }
                        return;
                    }
                    None => {
                        ui.label("Проверка общей папки…");
                        return;
                    }
                };
                let setup = startup != Startup::Ready;
                let title = if setup { "Настройка доски" } else { "Вход на доску" };
                ui.label(RichText::new(title).size(24.0).strong());
                if setup {
                    if startup == Startup::Legacy {
                        ui.label("Список пользователей будет зашифрован. Карточки сохранятся. Назначьте участникам новые секретные логины после входа.");
                    }
                    ui.label("Имя тимлида");
                    ui.add_enabled(
                        !self.session_pending,
                        TextEdit::singleline(&mut self.setup_name).char_limit(100).desired_width(f32::INFINITY),
                    );
                }
                ui.label("Секретный логин");
                let input = ui.add_enabled(
                    !self.session_pending,
                    TextEdit::singleline(&mut *self.login_input)
                        .password(!setup)
                        .id(Id::new("board-login"))
                        .char_limit(MAX_LOGIN)
                        .desired_width(f32::INFINITY),
                );
                clear_login_history(ui, input.id);
                self.info_button(ui);
                if setup {
                    ui.label("Сохраните логин перед продолжением.");
                    if ui.add_enabled(!self.session_pending, Button::new("Сгенерировать")).clicked() {
                        self.login_input = random_login();
                    }
                }
                let reset_required = startup == (Startup::New { reset: true });
                if reset_required {
                    ui.add_enabled(
                        !self.session_pending,
                        egui::Checkbox::new(&mut self.confirmed_reset, "Удалить все старые карточки и комментарии"),
                    );
                }
                let enter = (input.has_focus() || input.lost_focus())
                    && ui.input(|input| input.key_pressed(egui::Key::Enter));
                let ready = !self.session_pending
                    && !self.login_input.trim().is_empty()
                    && (!setup || !self.setup_name.trim().is_empty())
                    && (!reset_required || self.confirmed_reset);
                let label = if setup { "Создать доступ тимлида" } else { "Войти" };
                let clicked = ui.add_enabled(ready, primary(label)).clicked();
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
                    ui.label(RichText::new("Подождите…").color(MUTED));
                } else if let Some(error) = &self.error {
                    ui.label(RichText::new(error).color(RED));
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
            self.error =
                Some("Подключение к общей папке прервано. Перезапустите приложение.".into());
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
        Frame::new()
            .inner_margin(Margin::symmetric(24, 14))
            .fill(WHITE)
            .show(ui, |ui| {
                let compact = ui.available_width() < 1080.0;
                ui.allocate_ui_with_layout(
                    egui::vec2(ui.available_width(), 61.0),
                    Layout::left_to_right(Align::Center),
                    |ui| {
                        let (rect, _) =
                            ui.allocate_exact_size(egui::vec2(36.0, 36.0), Sense::hover());
                        ui.painter().rect_filled(rect, 10, ACCENT);
                        for (x, height) in [(9.0, 12.0), (16.0, 18.0), (23.0, 9.0)] {
                            let start = rect.min + egui::vec2(x, 9.0);
                            ui.painter().rect_filled(
                                egui::Rect::from_min_size(start, egui::vec2(4.0, height)),
                                1,
                                WHITE,
                            );
                        }
                        ui.label(RichText::new("Канбан").size(20.0).strong());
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
                                    self.info_button(ui);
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
                                                RichText::new(user.role.label())
                                                    .size(12.0)
                                                    .color(MUTED),
                                            );
                                        },
                                    );
                                    ui.add_space(12.0);
                                    if ui
                                        .add_enabled(self.pending.is_none(), Button::new("Выйти"))
                                        .clicked()
                                    {
                                        self.login_input = Zeroizing::default();
                                        self.change_session(Command::SignOut);
                                    }
                                    if user.role == Role::Lead
                                        && ui
                                            .add_enabled(
                                                self.pending.is_none(),
                                                Button::new("Пользователи"),
                                            )
                                            .clicked()
                                    {
                                        self.error = None;
                                        self.manage_users = true;
                                        self.account_draft = None;
                                    }
                                    if ui.button("Календарь").clicked() {
                                        self.open_calendar(today);
                                    }
                                    if ui.button("Обновить").clicked() {
                                        let _ = self.commands.send(Command::Refresh);
                                    }
                                    let (label, color) = if update
                                        .is_some_and(|update| update.sync_error.is_none())
                                    {
                                        ("Общая папка доступна", GREEN)
                                    } else {
                                        ("Нет связи с доской", RED)
                                    };
                                    ui.label(
                                        RichText::new(if compact { "●" } else { label })
                                            .size(12.0)
                                            .color(color),
                                    )
                                    .on_hover_text(label);
                                }
                            },
                        );
                    },
                );
            });
    }

    fn upcoming_widget(
        &mut self,
        ui: &mut Ui,
        board: &Board,
        user: &str,
        today: NaiveDate,
        width: f32,
    ) {
        ui.allocate_ui_with_layout(
            egui::vec2(width, 59.0),
            Layout::top_down(Align::Min),
            |ui| {
                ui.spacing_mut().item_spacing.y = 2.0;
                ui.label(RichText::new("Ближайшие события").size(12.0).strong());
                let events = calendar::upcoming(board, user, today);
                if events.is_empty() {
                    ui.label(
                        RichText::new("Ближайших событий нет")
                            .size(12.0)
                            .color(MUTED),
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
                                calendar::TODAY_BACKGROUND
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
                                        let date = calendar::display_date(event.date);
                                        let remaining = calendar::remaining(event.date, today);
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
                                        ui.label(
                                            RichText::new(summary).size(11.0).color(
                                                if event.date < today { RED } else { MUTED },
                                            ),
                                        );
                                        if ui
                                            .add(
                                                egui::Label::new(
                                                    RichText::new(&title).size(12.0).color(ACCENT),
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

    fn info_button(&mut self, ui: &mut Ui) {
        if ui
            .add_sized(
                [22.0, 22.0],
                Button::new(RichText::new("i").strong())
                    .corner_radius(11)
                    .stroke(Stroke::new(1.0_f32, BORDER)),
            )
            .on_hover_text("О создателе")
            .clicked()
        {
            self.info_open = true;
        }
    }

    fn info_modal(&mut self, ctx: &Context) {
        let response = modal("creator-info").show(ctx, |ui| {
            ui.heading("О создателе");
            ui.label("Создано SSAVV13(Anton Bogolyubov)");
            ui.hyperlink_to(
                "Проект на GitHub",
                "https://github.com/SSAW13/local-kanban/tree/master",
            );
            ui.button("Закрыть").clicked()
        });
        if response.inner || response.should_close() {
            self.info_open = false;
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
        let busy = self.pending.is_some();
        let can_save = !busy && update.sync_error.is_none();
        let users = update
            .users
            .as_ref()
            .expect("Список пользователей загружен");
        let response = modal("team-calendar").show(ctx, |ui| {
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
            let close = ui.add_enabled(!busy, Button::new("Закрыть")).clicked();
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
        ui.horizontal(|ui| {
            ui.vertical(|ui| {
                ui.label(RichText::new("Доска команды").size(34.0).strong());
                let active = board
                    .tasks
                    .values()
                    .filter(|task| matches!(task.status, Status::Doing | Status::Review))
                    .count();
                ui.label(
                    RichText::new(format!(
                        "Всего задач: {}   ·   В работе и на проверке: {active}",
                        board.tasks.len()
                    ))
                    .size(14.0)
                    .color(MUTED),
                );
            });
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if actor.role == Role::Lead
                    && ui
                        .add_enabled(self.pending.is_none(), primary("+ Новая задача"))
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
                    RichText::new(format!("Напоминание · {}", reminder.text))
                        .strong()
                        .color(ACCENT),
                );
                if let Some(time) = calendar::local_time(reminder.at)
                    && ui.link("Открыть в календаре").clicked()
                {
                    self.open_calendar(time.date_naive());
                }
                if ui
                    .add_enabled(
                        self.pending.is_none() && update.sync_error.is_none(),
                        Button::new("Готово"),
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
                    .hint_text("Поиск по задаче или исполнителю")
                    .desired_width(280.0),
            );
            ui.selectable_value(&mut self.mine, false, "Все задачи");
            ui.selectable_value(&mut self.mine, true, "Мои задачи");
        });
        if let Some(error) = update.sync_error.as_ref().or(self.error.as_ref()) {
            ui.label(RichText::new(error).color(RED));
        }
        ui.add_space(9.0);

        let users = update
            .users
            .as_ref()
            .expect("Доска открыта для известного пользователя");
        let search = self.search.trim().to_lowercase();
        let matches = |task: &Task| {
            (!self.mine || task.assignee.as_deref() == Some(&actor.id))
                && (search.is_empty()
                    || task.title.to_lowercase().contains(&search)
                    || task.description.to_lowercase().contains(&search)
                    || format!("#{}", task.id).contains(&search)
                    || assignee_name(task, update).to_lowercase().contains(&search))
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
                                Color32::from_rgb(232, 227, 251)
                            } else {
                                BACKGROUND
                            })
                            .stroke(Stroke::new(1.0_f32, if accepts { ACCENT } else { BORDER }))
                            .corner_radius(12)
                            .inner_margin(10)
                            .show(ui, |ui| {
                                ui.with_layout(Layout::top_down(Align::Min), |ui| {
                                    ui.set_width(column_width - 22.0);
                                    ui.set_min_height(paint_height - 22.0);
                                    let (tint, ink) = status_colors(status);
                                    Frame::new()
                                        .fill(tint)
                                        .inner_margin(Margin::symmetric(8, 8))
                                        .corner_radius(7)
                                        .show(ui, |ui| {
                                            ui.set_width(column_width - 38.0);
                                            ui.horizontal(|ui| {
                                                ui.label(
                                                    RichText::new(status.label())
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
                                            RichText::new("Нет задач").size(13.0).color(MUTED),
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
        let busy = self.pending.is_some();
        let can_save = !busy && actor.role == Role::Lead && update.sync_error.is_none();
        let response = modal("new-task").show(ctx, |ui| {
            ui.set_width(480.0);
            ui.label(RichText::new("Новая задача").size(24.0).strong());
            ui.label("Название");
            ui.add_enabled(
                !busy,
                TextEdit::singleline(&mut self.draft.title)
                    .char_limit(140)
                    .desired_width(f32::INFINITY),
            );
            ui.label("Описание");
            ui.add_enabled(
                !busy,
                TextEdit::multiline(&mut self.draft.description)
                    .char_limit(6000)
                    .desired_rows(5)
                    .desired_width(f32::INFINITY),
            );
            ui.label("Исполнитель");
            let users = update
                .users
                .as_ref()
                .expect("Список пользователей загружен");
            ui.add_enabled_ui(!busy, |ui| {
                ComboBox::from_id_salt("create-assignee")
                    .width(240.0)
                    .selected_text(
                        self.draft
                            .assignee
                            .as_ref()
                            .map(|login| user_name(login, users))
                            .unwrap_or("Без исполнителя"),
                    )
                    .show_ui(ui, |ui| {
                        ui.selectable_value(&mut self.draft.assignee, None, "Без исполнителя");
                        for user in users.values() {
                            ui.selectable_value(
                                &mut self.draft.assignee,
                                Some(user.id.clone()),
                                &user.name,
                            );
                        }
                    });
            });
            ui.label("Срок исполнения (необязательно)");
            ui.add_enabled(
                !busy,
                TextEdit::singleline(&mut self.draft.deadline)
                    .char_limit(10)
                    .hint_text("ДД.ММ.ГГГГ")
                    .desired_width(145.0),
            );
            let deadline = calendar::parse_deadline(&self.draft.deadline);
            if let Err(error) = deadline {
                ui.label(RichText::new(error).color(RED));
            }
            let status = if self.draft.assignee.is_some() {
                Status::Assigned
            } else {
                Status::Idea
            };
            ui.label(
                RichText::new(format!("Колонка после создания: «{}»", status.label()))
                    .size(13.0)
                    .color(MUTED),
            );
            self.message(ui, update);
            ui.horizontal(|ui| {
                if ui
                    .add_enabled(
                        can_save && !self.draft.title.trim().is_empty() && deadline.is_ok(),
                        primary("Создать задачу"),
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
                ui.add_enabled(!busy, Button::new("Закрыть")).clicked()
            })
            .inner
        });
        if !busy && (response.inner || response.should_close()) {
            self.create = false;
            self.error = None;
        }
    }

    fn task_modal(&mut self, ctx: &Context, task: &Task, update: &Update, actor: &User) {
        let busy = self.pending.is_some();
        let can_save = !busy && update.sync_error.is_none();
        let users = update
            .users
            .as_ref()
            .expect("Список пользователей загружен");
        let response = modal("task-details").show(ctx, |ui| {
            ui.set_width(525.0);
            ui.horizontal(|ui| {
                ui.label(
                    RichText::new(format!("#{:03}", task.id))
                        .strong()
                        .color(ACCENT),
                );
                ui.label(
                    RichText::new(task.status.label())
                        .strong()
                        .color(status_colors(task.status).1),
                );
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    ui.label(RichText::new(date(task.time)).color(MUTED).size(12.0));
                });
            });
            ui.label(RichText::new(&task.title).size(23.0).strong());
            ui.label(RichText::new(format!("Автор: {}", task.author)).color(MUTED));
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
                ui.label(RichText::new("Исполнитель").strong());
                let eligible: Vec<_> = users
                    .values()
                    .filter(|candidate| task.can_assign(actor, candidate, users))
                    .collect();
                if eligible.is_empty() {
                    ui.label(assignee_name(task, update));
                } else {
                    ui.add_enabled_ui(can_save, |ui| {
                        ComboBox::from_id_salt(("assign", task.id))
                            .width(150.0)
                            .selected_text(assignee_name(task, update))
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
                    if ui.add_enabled(can_save, Button::new(to.label())).clicked() {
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
                RichText::new(format!("Комментарии ({})", task.comments.len()))
                    .size(16.0)
                    .strong(),
            );
            if task.comments.is_empty() {
                ui.label(RichText::new("Комментариев пока нет").color(MUTED));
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
                                ui.label(RichText::new(date(comment.time)).color(MUTED).size(12.0));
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
                    .hint_text("Написать комментарий"),
            );
            self.message(ui, update);
            ui.horizontal(|ui| {
                if ui
                    .add_enabled(
                        can_save && !self.comment.trim().is_empty(),
                        primary("Добавить комментарий"),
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
                ui.add_enabled(!busy, Button::new("Закрыть")).clicked()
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
        let mut action = None;
        ui.horizontal_wrapped(|ui| {
            ui.strong("Срок исполнения");
            if actor.role == Role::Lead
                && let Some(draft) = &mut self.deadline
            {
                ui.add_enabled(
                    can_save,
                    TextEdit::singleline(&mut draft.date)
                        .char_limit(10)
                        .hint_text("ДД.ММ.ГГГГ")
                        .desired_width(145.0),
                );
                let deadline = calendar::parse_deadline(&draft.date);
                if ui
                    .add_enabled(can_save && deadline.is_ok(), Button::new("Сохранить срок"))
                    .clicked()
                    && let Ok(deadline) = deadline
                {
                    action = Some(Action::SetDeadline {
                        task: task.id,
                        revision: draft.revision,
                        deadline,
                    });
                }
                if ui.add_enabled(can_save, Button::new("Отмена")).clicked() {
                    self.deadline = None;
                    self.error = None;
                }
                match deadline {
                    Err(error) => {
                        ui.label(RichText::new(error).color(RED));
                    }
                    Ok(_) => {
                        ui.label(RichText::new("Пустое поле убирает срок").weak());
                    }
                }
            } else {
                ui.label(
                    task.deadline
                        .map(calendar::display_date)
                        .unwrap_or_else(|| "Не указан".into()),
                );
                if actor.role == Role::Lead
                    && ui.add_enabled(can_save, Button::new("Изменить")).clicked()
                {
                    self.deadline = Some(DeadlineDraft {
                        revision: task.revision,
                        date: task
                            .deadline
                            .map(calendar::display_date)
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
        let (Ok(users), Some(revision)) = (&update.users, update.accounts_revision) else {
            return;
        };
        let response = modal("manage-users").show(ctx, |ui| {
            ui.set_width(465.0);
            ui.heading("Пользователи");
            if let Some(draft) = &mut self.account_draft {
                ui.label("Имя");
                ui.add_enabled(
                    !self.account_pending,
                    TextEdit::singleline(&mut draft.name)
                        .char_limit(100)
                        .desired_width(f32::INFINITY),
                );
                ui.add_enabled_ui(!self.account_pending, |ui| {
                    ComboBox::from_id_salt("manage-user-role")
                        .selected_text(draft.role.label())
                        .show_ui(ui, |ui| {
                            for role in [Role::Lead, Role::Assistant, Role::Developer] {
                                ui.selectable_value(&mut draft.role, role, role.label());
                            }
                        });
                });
                ui.label("Новый секретный логин");
                let hint = if draft.id.is_some() {
                    "Оставьте пустым, чтобы сохранить текущий"
                } else {
                    "Введите секретный логин"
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
                    .add_enabled(!self.account_pending, Button::new("Сгенерировать"))
                    .clicked()
                {
                    draft.login = random_login();
                }
                if draft.id.is_some() {
                    ui.add_enabled(
                        !self.account_pending,
                        egui::Checkbox::new(
                            &mut draft.confirm_remove,
                            "Удалить эту учётную запись",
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
                                    Button::new("Удалить"),
                                )
                                .clicked()
                                && let Some(id) = &draft.id
                            {
                                command = Some(EditAccount::Remove(id.clone()));
                            }
                        } else if ui
                            .add_enabled(!stale && ready, primary("Сохранить"))
                            .clicked()
                        {
                            command = Some(EditAccount::Save {
                                id: draft.id.clone(),
                                name: draft.name.clone(),
                                role: draft.role,
                                login: Zeroizing::new(draft.login.to_string()),
                            });
                        }
                        ui.add_enabled(!self.account_pending, Button::new("Назад"))
                            .clicked()
                    })
                    .inner;
                if stale {
                    ui.label(
                        RichText::new("Список изменился. Откройте пользователя заново.").color(RED),
                    );
                }
                if let Some(command) = command {
                    self.error = None;
                    self.account_pending = self
                        .commands
                        .send(Command::EditAccount(draft.revision, command))
                        .is_ok();
                    if !self.account_pending {
                        self.error = Some(
                            "Не удалось отправить изменение. Перезапустите приложение.".into(),
                        );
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
                            ui.label(user.role.label());
                            if update.users_without_login.contains(&user.id) {
                                ui.label(RichText::new("Логин не задан").color(MUTED));
                            }
                        });
                    }
                });
                if ui.button("Добавить пользователя").clicked() {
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
                ui.label(RichText::new(error).color(RED));
            }
            if self.account_pending {
                ui.label("Сохранение…");
            }
            ui.add_enabled(!self.account_pending, Button::new("Закрыть"))
                .clicked()
        });
        if !self.account_pending && (response.inner || response.should_close()) {
            self.manage_users = false;
            self.account_draft = None;
            self.error = None;
        }
    }

    fn message(&self, ui: &mut Ui, update: &Update) {
        if let Some(text) = self.error.as_ref().or(update.sync_error.as_ref()) {
            ui.label(RichText::new(text).color(RED));
        }
        if self.pending.is_some() {
            ui.label(RichText::new("Сохранение…").color(MUTED));
        }
    }
}

impl eframe::App for App {
    fn update(&mut self, ctx: &Context, _frame: &mut eframe::Frame) {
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
            .frame(Frame::new().fill(WHITE))
            .show(ctx, |ui| {
                self.header(ui, actor, latest.as_ref(), today);
            });
        let actor = actor.filter(|_| !self.session_pending);
        egui::CentralPanel::default()
            .frame(
                Frame::new()
                    .fill(BACKGROUND)
                    .inner_margin(Margin::symmetric(24, 20)),
            )
            .show(ctx, |ui| {
                if let (Some(update), Some(actor)) = (&latest, actor) {
                    self.board(ui, &update.board, update, actor, now);
                } else {
                    self.sign_in_form(ui, latest.as_ref());
                }
            });
        if self.info_open {
            self.info_modal(ctx);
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

fn modal(id: &'static str) -> Modal {
    Modal::new(Id::new(id)).frame(
        Frame::new()
            .fill(WHITE)
            .corner_radius(14)
            .inner_margin(20)
            .stroke(Stroke::new(1.0_f32, BORDER)),
    )
}

fn primary(label: &str) -> Button<'_> {
    Button::new(RichText::new(label).color(WHITE).strong())
        .fill(ACCENT)
        .corner_radius(7)
}

fn date(timestamp: i64) -> String {
    DateTime::from_timestamp(timestamp, 0)
        .map(|utc| {
            utc.with_timezone(&Local)
                .format("%d.%m.%Y %H:%M")
                .to_string()
        })
        .unwrap_or_default()
}

fn user_name<'a>(login: &'a str, users: &'a std::collections::BTreeMap<String, User>) -> &'a str {
    users.get(login).map_or(login, |user| user.name.as_str())
}

fn assignee_name<'a>(task: &'a Task, update: &'a Update) -> &'a str {
    task.assignee
        .as_deref()
        .map(|login| {
            user_name(
                login,
                update
                    .users
                    .as_ref()
                    .expect("Список пользователей загружен"),
            )
        })
        .unwrap_or("Без исполнителя")
}

fn status_colors(status: Status) -> (Color32, Color32) {
    let (background, foreground) = match status {
        Status::Idea => ([231, 231, 242], [76, 69, 111]),
        Status::Assigned => ([225, 235, 253], [38, 76, 150]),
        Status::Doing => ([255, 239, 214], [118, 73, 20]),
        Status::Review => ([239, 228, 254], [100, 55, 153]),
        Status::Done => ([222, 244, 231], [29, 108, 68]),
    };
    (
        Color32::from_rgb(background[0], background[1], background[2]),
        Color32::from_rgb(foreground[0], foreground[1], foreground[2]),
    )
}

fn card(
    ui: &mut Ui,
    task: &Task,
    users: &std::collections::BTreeMap<String, User>,
    width: f32,
    draggable: bool,
) -> bool {
    let surface = Frame::new()
        .fill(WHITE)
        .stroke(Stroke::new(1.0_f32, BORDER))
        .corner_radius(8)
        .inner_margin(10)
        .show(ui, |ui| {
            ui.set_width(width - 22.0);
            ui.label(
                RichText::new(format!("#{:03}", task.id))
                    .size(11.0)
                    .color(MUTED)
                    .strong(),
            );
            ui.add(egui::Label::new(RichText::new(&task.title).size(15.0).strong()).wrap());
            ui.label(
                RichText::new(
                    task.assignee
                        .as_deref()
                        .map(|login| user_name(login, users))
                        .unwrap_or("Без исполнителя"),
                )
                .size(12.0)
                .color(MUTED),
            );
            if let Some(deadline) = task.deadline {
                ui.label(
                    RichText::new(format!("До {}", calendar::display_date(deadline)))
                        .size(12.0)
                        .color(MUTED),
                );
            }
            if !task.comments.is_empty() {
                ui.label(
                    RichText::new(format!("Комментариев: {}", task.comments.len()))
                        .size(11.0)
                        .color(MUTED),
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
