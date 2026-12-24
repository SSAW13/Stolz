mod details;
use std::{
    path::PathBuf,
    sync::mpsc::{Receiver, Sender},
};

use chrono::{DateTime, Datelike, Local, NaiveDate};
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
    motion,
    preferences::{Palette, Preferences, Theme},
    season::{self, Holiday},
    storage::Startup,
    worker::{self, Command, Update},
};

const BRAND_NAME: &str = "Stolz";
const DISPLAY_VERSION: &str = env!("CARGO_PKG_VERSION");
const APRIL_DIALOG: &str = "april-rickroll";
const DISPLAY_FONT: &str = "Montserrat Bold";
const LANE_GAP: f32 = 12.0;
const LANE_PADDING: i8 = 10;

const SETTINGS_DIALOG: &str = "settings";
const CALENDAR_DIALOG: &str = "team-calendar";
const USERS_DIALOG: &str = "manage-users";
const CREATE_DIALOG: &str = "new-task";
const TASK_DIALOG: &str = "task-details";

#[derive(Clone, Copy)]
struct Drag {
    task: u64,
    revision: u64,
    size: egui::Vec2,
    grab_offset: egui::Vec2,
}

#[derive(Clone, Copy)]
enum AfterSave {
    Board,
    Create,
    Comment,
    Block,
    Check,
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

// https://media.giphy.com/media/Vuw9m5wXviFIQ/giphy.gif
// Decode only while the April dialog is open. Keep one frame on the GPU.
struct Rickroll {
    frames: Vec<image::Frame>,
    texture: egui::TextureHandle,
    index: usize,
    next_frame: f64,
}

impl Rickroll {
    fn new(ctx: &Context) -> Self {
        use image::AnimationDecoder;
        let gif = std::io::Cursor::new(include_bytes!("rickroll.gif").as_slice());
        let frames = image::codecs::gif::GifDecoder::new(gif)
            .expect("bundled Rickroll GIF")
            .into_frames()
            .take(if Preferences::current(ctx).reduced_motion {
                1
            } else {
                usize::MAX
            })
            .collect::<image::ImageResult<Vec<_>>>()
            .expect("valid Rickroll frames");
        let texture = ctx.load_texture(
            "rickroll",
            Self::pixels(&frames[0]),
            egui::TextureOptions::LINEAR,
        );
        let next_frame = ctx.input(|i| i.time) + Self::delay(&frames[0]);
        Self {
            frames,
            texture,
            index: 0,
            next_frame,
        }
    }

    fn pixels(frame: &image::Frame) -> egui::ColorImage {
        let pixels = frame.buffer();
        egui::ColorImage::from_rgba_unmultiplied(
            [pixels.width() as usize, pixels.height() as usize],
            pixels,
        )
    }

    fn delay(frame: &image::Frame) -> f64 {
        let (ms, divisor) = frame.delay().numer_denom_ms();
        if ms == 0 {
            0.1
        } else {
            f64::from(ms) / f64::from(divisor) / 1000.
        }
    }

    fn show(&mut self, ui: &mut Ui) {
        let now = ui.input(|i| i.time);
        if self.frames.len() > 1 && now >= self.next_frame {
            self.index = (self.index + 1) % self.frames.len();
            let frame = &self.frames[self.index];
            self.texture
                .set(Self::pixels(frame), egui::TextureOptions::LINEAR);
            self.next_frame = now + Self::delay(frame);
        }
        let size = self.texture.size_vec2();
        ui.image((self.texture.id(), size * (ui.available_width() / size.x)));
        if self.frames.len() > 1 {
            ui.ctx()
                .request_repaint_after(std::time::Duration::from_secs_f64(self.next_frame - now));
        }
    }
}

#[derive(Clone, Copy, Default, PartialEq)]
enum DeadlineFilter {
    #[default]
    All,
    Overdue,
    Today,
    ThisWeek,
}

impl DeadlineFilter {
    fn label(self) -> Text {
        match self {
            Self::All => Text::AnyDeadline,
            Self::Overdue => Text::PastDue,
            Self::Today => Text::TodayButton,
            Self::ThisWeek => Text::DueThisWeek,
        }
    }

    fn includes(self, status: Status, deadline: Option<NaiveDate>, today: NaiveDate) -> bool {
        match (self, status, deadline) {
            (Self::All, _, _) => true,
            (_, Status::Done, _) | (_, _, None) => false,
            (Self::Overdue, _, Some(date)) => date < today,
            (Self::Today, _, Some(date)) => date == today,
            (Self::ThisWeek, _, Some(date)) => date.iso_week() == today.iso_week(),
        }
    }
}

pub struct App {
    commands: Sender<Command>,
    inbox: Receiver<Update>,
    latest: Option<Update>,
    login_input: Zeroizing<String>,
    setup_name: String,
    confirmed_reset: bool,
    style_date: NaiveDate,
    archive_open: bool,
    deleting: Option<(u64, u64)>,
    manage_users: bool,
    account_draft: Option<AccountDraft>,
    account_pending: bool,
    session_pending: bool,
    pending: Option<AfterSave>,
    error: Option<AppError>,
    search: String,
    mine: bool,
    deadline_filter: DeadlineFilter,
    blocked_only: bool,
    panel: details::Panel,
    selected: Option<u64>,
    deadline: Option<DeadlineDraft>,
    calendar: Option<Calendar>,
    rickroll: Option<Rickroll>,
    settings_open: bool,
    preferences: Preferences,
    settings_error: Option<AppError>,
    create: bool,
    create_saved: bool,
    draft: Draft,
    comment: String,
}

impl App {
    pub fn new(ctx: Context, root: Result<PathBuf>, preferences: Preferences) -> Self {
        let mut fonts = egui::FontDefinitions::default();
        fonts.font_data.insert(
            DISPLAY_FONT.into(),
            egui::FontData::from_static(include_bytes!("fonts/Montserrat-Bold.otf")).into(),
        );
        let mut display_fonts = vec![DISPLAY_FONT.into()];
        display_fonts.extend(
            fonts.families[&egui::FontFamily::Proportional]
                .iter()
                .cloned(),
        );
        fonts.families.insert(display_family(), display_fonts);
        ctx.set_fonts(fonts);
        preferences.install(&ctx);
        let (commands, inbox) = worker::start(ctx, root);
        Self {
            commands,
            inbox,
            latest: None,
            login_input: Zeroizing::new(String::new()),
            setup_name: String::new(),
            confirmed_reset: false,
            style_date: Local::now().date_naive(),
            archive_open: false,
            deleting: None,
            manage_users: false,
            account_draft: None,
            account_pending: false,
            session_pending: false,
            pending: None,
            error: None,
            search: String::new(),
            mine: false,
            deadline_filter: DeadlineFilter::All,
            blocked_only: false,
            panel: details::Panel::default(),
            selected: None,
            deadline: None,
            calendar: None,
            rickroll: None,
            settings_open: false,
            preferences,
            settings_error: None,
            create: false,
            create_saved: false,
            draft: Draft::default(),
            comment: String::new(),
        }
    }

    fn change_session(&mut self, command: Command) {
        if self.commands.send(command).is_err() {
            self.error = Some(Text::RestartSignIn.into());
            return;
        }
        self.rickroll = None;
        self.session_pending = true;
        self.error = None;
        self.reset_filters();
        self.selected = None;
        self.deadline = None;
        self.calendar = None;
        self.settings_open = false;
        self.manage_users = false;
        self.account_draft = None;
        self.create = false;
        self.create_saved = false;
        self.draft = Draft::default();
        self.comment.clear();
    }

    fn show_sign_in(&mut self, ui: &mut Ui, update: Option<&Update>) {
        let bounds = ui.available_rect_before_wrap();
        let width = if bounds.height() < 440.0 {
            348.0
        } else {
            376.0
        };
        egui::Area::new(Id::new("sign-in-form"))
            .constrain_to(bounds)
            .pivot(egui::Align2::CENTER_CENTER)
            .fixed_pos(bounds.center())
            .default_width(width + 42.0)
            .show(ui.ctx(), |ui| {
                self.sign_in_form(ui, update, width, bounds.height());
            });
    }

    fn sign_in_form(&mut self, ui: &mut Ui, update: Option<&Update>, width: f32, height: f32) {
        let language = self.preferences.language;
        let tr = |key: Text| key.get(language);
        let palette = self.preferences.theme.palette();
        Frame::new()
            .fill(palette.surface)
            .stroke(Stroke::new(1.0_f32, palette.border))
            .corner_radius(12)
            .inner_margin(20)
            .show(ui, |ui| {
                ui.set_width(width);
                ui.set_max_height(height - 48.);
                ScrollArea::vertical().show(ui, |ui| {
                    ui.set_width(width);
                    ui.spacing_mut().item_spacing.y = 7.0;
                    ui.with_layout(Layout::top_down(Align::Center), |ui| {
                        ui.label(wordmark(palette, 40.0));
                    });
                    ui.add_space(4.0);
                    let startup = update.map(|update| &update.startup);
                    let setup = matches!(startup, Some(Ok(Startup::Legacy | Startup::New { .. })));
                    ui.horizontal(|ui| {
                        let title = if setup {
                            tr(Text::BoardSetup)
                        } else {
                            tr(Text::SignInTitle)
                        };
                        ui.label(RichText::new(title).size(24.0).strong());
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            self.settings_button(ui);
                        });
                    });
                    ui.add(
                        egui::Label::new(
                            RichText::new(tr(Text::Tagline))
                                .size(13.0)
                                .color(palette.muted),
                        )
                        .wrap(),
                    );
                    ui.separator();

                    let startup = match startup {
                        Some(Ok(startup)) => *startup,
                        Some(Err(error)) => {
                            ui.add(
                                egui::Label::new(
                                    RichText::new(error.localized(language)).color(palette.danger),
                                )
                                .wrap(),
                            );
                            if ui.button(tr(Text::Retry)).clicked() {
                                let _ = self.commands.send(Command::Refresh);
                            }
                            return;
                        }
                        None => {
                            ui.label(tr(Text::CheckingFolder));
                            return;
                        }
                    };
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
                    let button_size = egui::vec2(width, 34.0);
                    let april = !setup
                        && season::holiday(self.style_date, language) == Some(Holiday::April);
                    let clicked = ui
                        .allocate_ui_with_layout(
                            button_size,
                            Layout::left_to_right(Align::Center).with_main_align(Align::Center),
                            |ui| {
                                if ready && april && !self.preferences.reduced_motion {
                                    let rect = ui.available_rect_before_wrap();
                                    let key = ui.id().with("april");
                                    let (now, pointer) =
                                        ui.input(|i| (i.time, i.pointer.hover_pos()));
                                    let mut state = ui.data(|d| d.get_temp::<(f64, bool)>(key));
                                    if state.is_none() && pointer.is_some_and(|p| rect.contains(p))
                                    {
                                        state = Some((now, false));
                                    }
                                    if let Some((start, mut right)) = state
                                        && now - start < 2.5
                                    {
                                        let target = |right: bool| {
                                            egui::Rect::from_min_size(
                                                rect.min
                                                    + egui::vec2(
                                                        if right { width - 144. } else { 0. },
                                                        0.,
                                                    ),
                                                egui::vec2(144., 34.),
                                            )
                                        };
                                        if pointer
                                            .is_some_and(|p| target(right).expand(8.).contains(p))
                                        {
                                            right = !right;
                                        }
                                        ui.data_mut(|d| d.insert_temp(key, (start, right)));
                                        ui.ctx().request_repaint_after(
                                            std::time::Duration::from_secs_f64(2.5 - (now - start)),
                                        );
                                        return ui
                                            .put(target(right), primary(palette, label))
                                            .clicked();
                                    }
                                }
                                ui.add_enabled(ready, primary(palette, label).min_size(button_size))
                                    .clicked()
                            },
                        )
                        .inner;
                    if april {
                        let button = ui.add_enabled(
                            !self.session_pending,
                            Button::new(tr(Text::AprilSignIn)).min_size(button_size),
                        );
                        if button.clicked() {
                            motion::open(ui.ctx(), APRIL_DIALOG, button.rect.center());
                            self.rickroll = Some(Rickroll::new(ui.ctx()));
                        }
                    }
                    if self.rickroll.is_none() && ready && (clicked || (enter && !setup)) {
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
                    // Reserve the same space while idle, signing in, and displaying a rejection.
                    let (status_rect, _) =
                        ui.allocate_exact_size(egui::vec2(width, 46.0), Sense::hover());
                    let message = if self.session_pending {
                        Some((tr(Text::PleaseWait).to_owned(), palette.muted))
                    } else {
                        self.error
                            .as_ref()
                            .map(|error| (error.localized(language), palette.danger))
                    };
                    if let Some((message, color)) = message {
                        let mut status = ui.new_child(
                            egui::UiBuilder::new()
                                .id_salt("sign-in-status")
                                .max_rect(status_rect)
                                .layout(Layout::top_down(Align::Min)),
                        );
                        status.set_clip_rect(ui.clip_rect().intersect(status_rect));
                        status
                            .add(egui::Label::new(RichText::new(&message).color(color)).wrap())
                            .on_hover_text(message);
                    }
                });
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

    fn receive(&mut self, ctx: &Context) {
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
            if !actor.is_some_and(|u| u.role != Role::Developer) {
                self.archive_open = false;
                self.deleting = None;
            }
            if self
                .selected
                .is_some_and(|id| !update.board.tasks.contains_key(&id))
            {
                self.selected = None;
                self.deleting = None;
            }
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
                            self.create_saved = true;
                            if motion::dismiss(ctx, CREATE_DIALOG, true) {
                                self.create = false;
                                self.create_saved = false;
                                self.draft = Draft::default();
                            }
                        }
                        Some(AfterSave::Block) => self.panel.reason = None,
                        Some(AfterSave::Check) => self.panel.item.clear(),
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

    fn header(&mut self, ui: &mut Ui, user: &User, update: &Update, today: NaiveDate) {
        let language = self.preferences.language;
        let palette = self.preferences.theme.palette();
        Frame::new()
            .inner_margin(Margin::symmetric(workspace_margin(ui.ctx()).left, 8))
            .fill(palette.surface)
            .show(ui, |ui| {
                let row_height = 92.0;
                ui.allocate_ui_with_layout(
                    egui::vec2(ui.available_width(), row_height),
                    Layout::left_to_right(Align::Center),
                    |ui| {
                        ui.label(wordmark(palette, 27.0));
                        let reserved = 610.;
                        let width =
                            (ui.available_width() - reserved).clamp(240.0, 630.0) * 2.0 / 3.0;
                        self.upcoming_widget(ui, &update.board, &user.id, today, width);
                        ui.allocate_ui_with_layout(
                            egui::vec2(ui.available_width(), row_height),
                            Layout::right_to_left(Align::Center),
                            |ui| {
                                if ui
                                    .add_enabled(
                                        self.pending.is_none(),
                                        Button::new(Text::SignOut.get(language)),
                                    )
                                    .clicked()
                                {
                                    self.login_input = Zeroizing::default();
                                    self.change_session(Command::SignOut);
                                }
                                self.settings_button(ui);
                                ui.allocate_ui_with_layout(
                                    egui::vec2(124.0, 36.0),
                                    Layout::top_down(Align::Min),
                                    |ui| {
                                        ui.add(
                                            egui::Label::new(
                                                RichText::new(&user.name).size(14.0).strong(),
                                            )
                                            .truncate(),
                                        )
                                        .on_hover_text(&user.name);
                                        let role = user.role.label(language);
                                        ui.add(
                                            egui::Label::new(
                                                RichText::new(role).size(11.0).color(palette.muted),
                                            )
                                            .truncate(),
                                        )
                                        .on_hover_text(role);
                                    },
                                );
                                {
                                    ui.add_space(12.0);
                                    self.session_controls(ui, user, update, today);
                                }
                            },
                        );
                    },
                );
                if season::holiday(today, language) == Some(Holiday::Winter) {
                    season::lights(
                        ui.painter(),
                        ui.min_rect().translate(egui::vec2(0., -5.)),
                        false,
                    );
                }
            });
    }

    fn session_controls(&mut self, ui: &mut Ui, user: &User, update: &Update, today: NaiveDate) {
        let language = self.preferences.language;
        let tr = |key: Text| key.get(language);
        let palette = self.preferences.theme.palette();

        if user.role == Role::Lead {
            let button = ui.add_enabled(self.pending.is_none(), Button::new(tr(Text::Users)));
            if button.clicked() {
                motion::open(ui.ctx(), USERS_DIALOG, button.rect.center());
                self.error = None;
                self.manage_users = true;
                self.account_draft = None;
            }
        }
        let calendar = ui.button(tr(Text::Calendar));
        if calendar.clicked() {
            self.open_calendar(today, ui.ctx(), calendar.rect.center());
        }
        if ui.button(tr(Text::Refresh)).clicked() {
            let _ = self.commands.send(Command::Refresh);
        }
        let (label, color) = if update.sync_error.is_none() {
            (tr(Text::Connected), palette.success)
        } else {
            (tr(Text::Disconnected), palette.danger)
        };
        let (rect, status) = ui.allocate_exact_size(egui::vec2(18.0, 24.0), Sense::hover());
        ui.painter().circle_filled(rect.center(), 4.0, color);
        status.on_hover_text(label);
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
        Frame::new()
            .fill(palette.input)
            .corner_radius(9)
            .inner_margin(Margin {
                left: 9,
                right: 9,
                top: 2,
                bottom: 5,
            })
            .show(ui, |ui| {
                ui.with_layout(Layout::top_down(Align::Min), |ui| {
                    ui.set_width(width);
                    ui.set_min_height(42.0);
                    ui.spacing_mut().item_spacing.y = 2.0;
                    ui.label(
                        RichText::new(tr(Text::Upcoming))
                            .font(egui::FontId::new(14.0, display_family()))
                            .color(palette.ink),
                    );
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
                        .max_height(67.0)
                        .auto_shrink([false, true])
                        .show(ui, |ui| {
                            for event in events {
                                let background = if event.date == today {
                                    palette.today
                                } else {
                                    Color32::TRANSPARENT
                                };
                                let date = calendar::display_date(event.date, language);
                                let remaining = calendar::remaining(event.date, today, language);
                                let (summary, title) = match event.kind {
                                    EventKind::Task(task) => (
                                        format!("{date} · {remaining}"),
                                        format!("#{:03} {}", task.id, task.title),
                                    ),
                                    EventKind::Reminder(reminder, time) => (
                                        format!("{date} {} · {remaining}", time.format("%H:%M")),
                                        reminder.text.clone(),
                                    ),
                                };
                                Frame::new()
                                    .fill(background)
                                    .corner_radius(5)
                                    .inner_margin(Margin::symmetric(5, 2))
                                    .show(ui, |ui| {
                                        ui.set_min_width(ui.available_width());
                                        let link = ui.add(
                                            egui::Label::new(
                                                RichText::new(&title)
                                                    .size(13.0)
                                                    .color(palette.accent),
                                            )
                                            .wrap()
                                            .sense(Sense::click()),
                                        );
                                        if link.clicked() {
                                            let origin = link.rect.center();
                                            match event.kind {
                                                EventKind::Task(task) => {
                                                    self.open_task(task.id, ui.ctx(), origin)
                                                }
                                                EventKind::Reminder(..) => {
                                                    self.open_calendar(event.date, ui.ctx(), origin)
                                                }
                                            }
                                        }
                                        ui.label(RichText::new(summary).size(11.0).color(
                                            if event.date < today {
                                                palette.danger
                                            } else {
                                                palette.muted
                                            },
                                        ));
                                    });
                            }
                        });
                });
            });
    }

    fn settings_button(&mut self, ui: &mut Ui) {
        let language = self.preferences.language;
        let tr = |key: Text| key.get(language);
        let palette = self.preferences.theme.palette();
        let button = ui
            .add(
                Button::new(RichText::new("⚙").size(17.0))
                    .min_size(egui::vec2(34.0, 28.0))
                    .corner_radius(7)
                    .stroke(Stroke::new(1.0_f32, palette.border)),
            )
            .on_hover_text(tr(Text::Settings));
        if button.clicked() {
            motion::open(ui.ctx(), SETTINGS_DIALOG, button.rect.center());
            self.settings_open = true;
        }
    }

    fn settings_modal(&mut self, ctx: &Context) {
        let language = self.preferences.language;
        let tr = |key: Text| key.get(language);
        let palette = self.preferences.theme.palette();
        let mut preferences = self.preferences;
        let response = show_dialog(
            ctx,
            SETTINGS_DIALOG,
            560.0,
            Some((tr(Text::Settings), true)),
            |ui| {
                ui.spacing_mut().item_spacing.y = 12.0;
                ui.add_space(4.0);
                ui.strong(tr(Text::Theme));
                ui.columns(Theme::ALL.len(), |columns| {
                    for (column, theme) in columns.iter_mut().zip(Theme::ALL) {
                        let button =
                            Button::selectable(preferences.theme == theme, theme.name(language));
                        if column
                            .add_sized([column.available_width(), 34.0], button)
                            .clicked()
                        {
                            preferences.theme = theme;
                        }
                    }
                });
                ui.horizontal(|ui| {
                    ui.strong(tr(Text::Language));
                    ComboBox::from_id_salt("app-language")
                        .width(185.)
                        .selected_text(preferences.language.name())
                        .show_ui(ui, |ui| {
                            for choice in Language::ALL {
                                ui.selectable_value(
                                    &mut preferences.language,
                                    choice,
                                    choice.name(),
                                );
                            }
                        });
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        ui.checkbox(&mut preferences.reduced_motion, tr(Text::ReducedMotion));
                    });
                });
                if let Some(error) = &self.settings_error {
                    ui.label(RichText::new(error.localized(language)).color(palette.danger));
                }

                ui.separator();
                ui.strong(tr(Text::Creator));
                ui.horizontal(|ui| {
                    ui.label(tr(Text::CreatedBy));
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        ui.hyperlink_to(tr(Text::ProjectGitHub), "https://github.com/SSAW13/Stolz");
                    });
                });
                ui.separator();
                ui.horizontal(|ui| {
                    ui.label(
                        RichText::new(format!("{} {}", tr(Text::Version), DISPLAY_VERSION))
                            .color(palette.muted),
                    );
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        ui.hyperlink_to(
                            format!("{} AGPL v3", tr(Text::License)),
                            "https://www.gnu.org/licenses/agpl-3.0.html",
                        );
                    });
                });
            },
        );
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
        if motion::dismiss(ctx, SETTINGS_DIALOG, response.should_close()) {
            self.settings_open = false;
        }
    }

    fn open_task(&mut self, id: u64, ctx: &Context, origin: egui::Pos2) {
        motion::open(ctx, TASK_DIALOG, origin);
        self.calendar = None;
        self.deleting = None;
        self.panel = details::Panel::default();
        self.selected = Some(id);
        self.deadline = None;
        self.comment.clear();
        self.error = None;
    }

    fn open_calendar(&mut self, date: NaiveDate, ctx: &Context, origin: egui::Pos2) {
        motion::open(ctx, CALENDAR_DIALOG, origin);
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
        let response = show_dialog(
            ctx,
            CALENDAR_DIALOG,
            780.0,
            Some((tr(Text::Calendar), !busy)),
            |ui| {
                let selection = self.calendar.as_mut().and_then(|calendar| {
                    calendar.show(ui, &update.board, actor, users, today, can_save)
                });
                self.message(ui, update);
                selection
            },
        );
        let close = response.should_close();
        let selection = response.inner;
        match selection {
            Some(Selection::OpenTask(id, origin)) => self.open_task(id, ctx, origin),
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
            None if !busy && motion::dismiss(ctx, CALENDAR_DIALOG, close) => {
                self.calendar = None;
                self.error = None;
            }
            None => {}
        }
    }

    fn reset_filters(&mut self) {
        self.search.clear();
        self.mine = false;
        self.deadline_filter = DeadlineFilter::All;
        self.blocked_only = false;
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
        let compact = ui.available_height() < 510.0;
        ui.horizontal(|ui| {
            ui.vertical(|ui| {
                ui.spacing_mut().item_spacing.y = 3.0;
                ui.label(
                    RichText::new(tr(Text::TeamBoard))
                        .size(if compact { 26.0 } else { 32.0 })
                        .strong(),
                );
                let active = board
                    .tasks
                    .values()
                    .filter(|task| matches!(task.status, Status::Doing | Status::Review))
                    .count();
                ui.label(
                    RichText::new(
                        Text::TaskTotals.format(language, &[&board.tasks.len(), &active]),
                    )
                    .size(13.0)
                    .color(palette.muted),
                );
            });
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if actor.role == Role::Lead {
                    let button =
                        ui.add_enabled(self.pending.is_none(), primary(palette, tr(Text::AddTask)));
                    if button.clicked() {
                        motion::open(ui.ctx(), CREATE_DIALOG, button.rect.center());
                        self.create = true;
                        self.create_saved = false;
                        self.error = None;
                    }
                }
                if actor.role != Role::Developer {
                    let b = ui.button(format!("{} ({})", tr(Text::Archive), board.archive.len()));
                    if b.clicked() {
                        motion::open(ui.ctx(), "archive", b.rect.center());
                        self.archive_open = true;
                        self.error = None;
                    }
                }
            });
        });

        if let Some((id, reminder)) = calendar::next_due(board, &actor.id, now.timestamp()) {
            Frame::new()
                .fill(palette.selection)
                .corner_radius(9)
                .inner_margin(Margin::symmetric(12, 7))
                .show(ui, |ui| {
                    ui.horizontal_wrapped(|ui| {
                        let message = Text::ReminderAlert.format(language, &[&reminder.text]);
                        ui.add_sized(
                            [ui.available_width().min(370.0), 20.0],
                            egui::Label::new(RichText::new(&message).strong()).truncate(),
                        )
                        .on_hover_text(&message);
                        if let Some(time) = calendar::local_time(reminder.at) {
                            let link = ui.link(tr(Text::InCalendar));
                            if link.clicked() {
                                self.open_calendar(time.date_naive(), ui.ctx(), link.rect.center());
                            }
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
                });
        }

        Frame::new()
            .fill(palette.surface)
            .stroke(Stroke::new(1.0_f32, palette.border))
            .corner_radius(10)
            .inner_margin(Margin::symmetric(10, 6))
            .show(ui, |ui| {
                ui.horizontal(|ui| {
                    let search_width = (ui.available_width() - 640.0).clamp(126.0, 360.0);
                    ui.add_sized(
                        [search_width, 30.0],
                        TextEdit::singleline(&mut self.search).hint_text(tr(Text::TaskSearch)),
                    );
                    ui.separator();
                    ui.selectable_value(&mut self.mine, false, tr(Text::AllTasks));
                    ui.selectable_value(&mut self.mine, true, tr(Text::MyTasks));
                    ui.separator();
                    ComboBox::from_id_salt("deadline-filter")
                        .width(148.)
                        .selected_text(tr(self.deadline_filter.label()))
                        .show_ui(ui, |ui| {
                            for choice in [
                                DeadlineFilter::All,
                                DeadlineFilter::Overdue,
                                DeadlineFilter::Today,
                                DeadlineFilter::ThisWeek,
                            ] {
                                ui.selectable_value(
                                    &mut self.deadline_filter,
                                    choice,
                                    tr(choice.label()),
                                );
                            }
                        });
                    ui.toggle_value(&mut self.blocked_only, tr(Text::FilterBlocked));
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        let active = self.mine
                            || self.blocked_only
                            || self.deadline_filter != DeadlineFilter::All
                            || !self.search.is_empty();
                        if ui
                            .add_enabled(active, Button::new(tr(Text::ResetFilters)).frame(false))
                            .clicked()
                        {
                            self.reset_filters();
                        }
                    });
                });
            });
        if let Some(error) = update.sync_error.as_ref().or(self.error.as_ref()) {
            let message = error.localized(language);
            ui.add(egui::Label::new(RichText::new(&message).color(palette.danger)).truncate())
                .on_hover_text(&message);
        }
        ui.add_space(if compact { 2.0 } else { 6.0 });

        let users = update
            .users
            .as_ref()
            .expect("The active user has a loaded board");
        let search = self.search.trim().to_lowercase();
        let matches = |task: &Task| {
            (!self.mine || task.assignee.as_deref() == Some(&actor.id))
                && (!self.blocked_only || task.blocked.is_some())
                && self
                    .deadline_filter
                    .includes(task.status, task.deadline, now.date_naive())
                && (search.is_empty()
                    || task.title.to_lowercase().contains(&search)
                    || task.description.to_lowercase().contains(&search)
                    || task
                        .blocked
                        .as_ref()
                        .is_some_and(|reason| reason.to_lowercase().contains(&search))
                    || task
                        .checklist
                        .iter()
                        .any(|item| item.text.to_lowercase().contains(&search))
                    || format!("#{}", task.id).contains(&search)
                    || assignee_name(task, update, language)
                        .to_lowercase()
                        .contains(&search))
        };
        let mut visible: [Vec<&Task>; 5] = Default::default();
        for task in board.tasks.values().rev().filter(|task| matches(task)) {
            visible[task.status as usize].push(task);
        }
        let width = lane_width(ui.available_width());
        let height = (ui.available_height() - 10.0).max(104.0);
        let mut opened = None;
        let mut moved = None;
        let allow_write = update.sync_error.is_none() && self.pending.is_none();
        let drag = egui::DragAndDrop::payload::<Drag>(ui.ctx());
        ScrollArea::horizontal()
            .id_salt("board-lanes")
            .scroll_source(board_scroll_source())
            .auto_shrink([false, true])
            .show(ui, |ui| {
                ui.spacing_mut().item_spacing.x = LANE_GAP;
                ui.horizontal_top(|ui| {
                    for (status, tasks) in Status::ALL.into_iter().zip(visible) {
                        let accepts = drag.as_ref().is_some_and(|drag| {
                            allow_write
                                && board.tasks.get(&drag.task).is_some_and(|task| {
                                    task.revision == drag.revision && task.can_move(actor, status)
                                })
                        });
                        let highlight = ui.ctx().animate_bool(
                            ui.id().with(("lane-drop-highlight", status as usize)),
                            accepts,
                        );
                        let lane = Frame::new()
                            .fill(palette.input.lerp_to_gamma(palette.selection, highlight))
                            .stroke(Stroke::new(
                                1.0_f32,
                                palette.border.lerp_to_gamma(palette.accent, highlight),
                            ))
                            .corner_radius(12)
                            .inner_margin(LANE_PADDING)
                            .show(ui, |ui| {
                                ui.with_layout(Layout::top_down(Align::Min), |ui| {
                                    let inset = f32::from(LANE_PADDING) + 1.0;
                                    ui.set_width(width - 2.0 * inset);
                                    ui.set_min_height(height - 2.0 * inset);
                                    lane_heading(ui, status, tasks.len(), language, palette);
                                    let list_height = (height - 2.0 * inset - 32.0).max(48.0);
                                    ScrollArea::vertical()
                                        .id_salt(("lane-tasks", status as usize))
                                        .scroll_source(board_scroll_source())
                                        .max_height(list_height)
                                        .auto_shrink([false, false])
                                        .show(ui, |ui| {
                                            ui.spacing_mut().item_spacing.y = 8.0;
                                            if tasks.is_empty() {
                                                ui.add_space(4.0);
                                                ui.label(
                                                    RichText::new(tr(Text::NoTasks))
                                                        .size(12.0)
                                                        .color(palette.muted),
                                                );
                                            }
                                            for task in tasks {
                                                let draggable = allow_write
                                                    && [-1, 1].iter().any(|&direction| {
                                                        status.neighbor(direction).is_some_and(
                                                            |target| task.can_move(actor, target),
                                                        )
                                                    });
                                                let response = card(
                                                    ui,
                                                    task,
                                                    users,
                                                    now.date_naive(),
                                                    draggable,
                                                );
                                                if response.clicked() {
                                                    opened =
                                                        Some((task.id, response.rect.center()));
                                                }
                                            }
                                        });
                                });
                            })
                            .response;
                        if accepts && let Some(drag) = lane.dnd_release_payload::<Drag>() {
                            moved = Some(Action::Move {
                                task: drag.task,
                                revision: drag.revision,
                                to: status,
                            });
                        }
                    }
                });
            });
        if let Some((id, origin)) = opened {
            self.open_task(id, ui.ctx(), origin);
        }
        if let Some(drag) = egui::DragAndDrop::payload::<Drag>(ui.ctx())
            && let Some(task) = board.tasks.get(&drag.task)
            && let Some(pointer) = ui.input(|input| {
                input
                    .pointer
                    .primary_down()
                    .then(|| input.pointer.interact_pos())
                    .flatten()
            })
        {
            let rect = egui::Rect::from_min_size(pointer - drag.grab_offset, drag.size);
            paint_drag_preview(ui.ctx(), task, rect, palette);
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
        let response = show_dialog(ctx, CREATE_DIALOG, 502.0, None, |ui| {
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
                    .desired_rows(if ctx.content_rect().height() < 650.0 {
                        3
                    } else {
                        5
                    })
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
        if !busy
            && motion::dismiss(
                ctx,
                CREATE_DIALOG,
                response.inner || response.should_close(),
            )
        {
            self.create = false;
            if self.create_saved {
                self.draft = Draft::default();
                self.create_saved = false;
            }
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
        let response = show_dialog(ctx, TASK_DIALOG, 650.0, None, |ui| {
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
                    if ui
                        .add_enabled(!busy, Button::new("×"))
                        .on_hover_text(tr(Text::Close))
                        .clicked()
                    {
                        ui.close();
                    }
                    ui.label(
                        RichText::new(date(task.time, language))
                            .color(palette.muted)
                            .size(12.0),
                    );
                });
            });
            ui.label(RichText::new(&task.title).size(23.0).strong());
            let done = task.checklist.iter().filter(|item| item.done).count();
            ui.horizontal(|ui| {
                ui.selectable_value(
                    &mut self.panel.tab,
                    details::Tab::Overview,
                    tr(Text::TaskOverview),
                );
                ui.selectable_value(
                    &mut self.panel.tab,
                    details::Tab::Checklist,
                    format!("{}  {}/{}", tr(Text::Checklist), done, task.checklist.len()),
                );
                ui.selectable_value(
                    &mut self.panel.tab,
                    details::Tab::History,
                    tr(Text::TaskHistory),
                );
            });
            ui.separator();
            if self.panel.tab != details::Tab::Overview {
                self.message(ui, update);
                if self.panel.tab == details::Tab::Checklist {
                    self.task_checklist(ui, task, actor, can_save);
                } else {
                    details::history(ui, task, update, self.preferences);
                }
                return ui
                    .add_enabled(!busy, Button::new(tr(Text::Close)))
                    .clicked();
            }
            self.task_block(ui, task, actor, can_save);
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
            if task.can_manage(actor) {
                ui.add_enabled_ui(can_save, |ui| {
                    ui.horizontal(|ui| {
                        let (id, revision) = (task.id, task.revision);
                        if self.deleting == Some((id, revision)) {
                            if ui
                                .button(
                                    RichText::new(tr(Text::ConfirmDelete)).color(palette.danger),
                                )
                                .clicked()
                            {
                                self.save(Action::Delete { task: id, revision }, AfterSave::Board);
                            }
                            if ui.button(tr(Text::Cancel)).clicked() {
                                self.deleting = None;
                            }
                        } else {
                            if ui.button(tr(Text::ToArchive)).clicked() {
                                self.save(Action::Archive { task: id, revision }, AfterSave::Board);
                            }
                            if ui.button(tr(Text::Delete)).clicked() {
                                self.deleting = Some((id, revision));
                            }
                        }
                    })
                });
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
        if !busy && motion::dismiss(ctx, TASK_DIALOG, response.inner || response.should_close()) {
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
        let response = show_dialog(
            ctx,
            USERS_DIALOG,
            485.0,
            Some((tr(Text::Users), !self.account_pending)),
            |ui| {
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
                                    ui.selectable_value(
                                        &mut draft.role,
                                        role,
                                        role.label(language),
                                    );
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
                    ui.separator();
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
            },
        );
        if !self.account_pending && motion::dismiss(ctx, USERS_DIALOG, response.should_close()) {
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
        let zoom = ctx.zoom_factor();
        let target = (ctx.content_rect().width() * zoom / 1152.).clamp(0.8, 1.);
        if (target - zoom).abs() > 0.001 {
            ctx.set_zoom_factor(target);
        }
        self.receive(ctx);
        let now = Local::now();
        let today = now.date_naive();
        if self.style_date != today {
            self.rickroll = None;
            self.style_date = today;
            self.preferences.install(ctx);
        }
        ctx.request_repaint_after(std::time::Duration::from_secs(30));
        let latest = self.latest.take();
        let actor = latest.as_ref().and_then(|update| {
            if self.session_pending {
                return None;
            }
            update.users.as_ref().ok()?.get(update.account.as_deref()?)
        });
        if let (Some(actor), Some(update)) = (actor, latest.as_ref()) {
            egui::TopBottomPanel::top("header")
                .frame(Frame::new().fill(palette.surface))
                .show(ctx, |ui| self.header(ui, actor, update, today));
        }
        egui::CentralPanel::default()
            .frame(
                Frame::new()
                    .fill(palette.background)
                    .inner_margin(workspace_margin(ctx)),
            )
            .show(ctx, |ui| {
                if let (Some(update), Some(actor)) = (&latest, actor) {
                    let height = ui.available_height().max(430.);
                    ScrollArea::vertical()
                        .id_salt("workspace")
                        .auto_shrink([false, false])
                        .show(ui, |ui| {
                            ui.set_height(height);
                            if let Some(h) = season::holiday(today, self.preferences.language)
                                && !matches!(h, Holiday::Winter | Holiday::April)
                            {
                                season::draw(ui, self.preferences, h, false);
                                ui.add_space(44.);
                            }
                            self.board(ui, &update.board, update, actor, now);
                        });
                } else {
                    let holiday = season::holiday(today, self.preferences.language);
                    season::login_background(ui, self.preferences, holiday);
                    if holiday.is_some() {
                        ui.add_space(44.);
                    }
                    self.show_sign_in(ui, latest.as_ref());
                }
            });
        if let Some(animation) = &mut self.rickroll {
            let response =
                show_dialog(ctx, APRIL_DIALOG, 360., Some(("Rick Astley", true)), |ui| {
                    animation.show(ui)
                });
            if motion::dismiss(ctx, APRIL_DIALOG, response.should_close()) {
                self.rickroll = None;
            }
        } else if self.settings_open {
            self.settings_modal(ctx);
        } else if let (Some(update), Some(actor)) = (&latest, actor) {
            if self.archive_open && actor.role != Role::Developer {
                let lang = self.preferences.language;
                let r = show_dialog(
                    ctx,
                    "archive",
                    570.,
                    Some((Text::Archive.get(lang), true)),
                    |ui| {
                        self.message(ui, update);
                        if update.board.archive.is_empty() {
                            ui.label(Text::EmptyArchive.get(lang));
                        }
                        for task in update.board.archive.values().rev() {
                            ui.horizontal(|ui| {
                                if ui
                                    .add_enabled(
                                        task.can_manage(actor)
                                            && self.pending.is_none()
                                            && update.sync_error.is_none(),
                                        Button::new(Text::RestoreTask.get(lang)),
                                    )
                                    .clicked()
                                {
                                    self.save(
                                        Action::Restore {
                                            task: task.id,
                                            revision: task.revision,
                                        },
                                        AfterSave::Board,
                                    );
                                }
                                ui.label(format!(
                                    "#{} · {} · {}",
                                    task.id,
                                    task.status.label(lang),
                                    task.title
                                ));
                            });
                            ui.separator();
                        }
                    },
                );
                if motion::dismiss(ctx, "archive", r.should_close()) {
                    self.archive_open = false;
                }
            } else if self.calendar.is_some() {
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

fn display_family() -> egui::FontFamily {
    egui::FontFamily::Name(DISPLAY_FONT.into())
}

fn wordmark(palette: Palette, size: f32) -> RichText {
    RichText::new(BRAND_NAME)
        .font(egui::FontId::new(size, display_family()))
        .extra_letter_spacing(-size * 0.045)
        .color(palette.accent)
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

fn show_dialog<R>(
    ctx: &Context,
    id: &'static str,
    preferred_width: f32,
    title: Option<(&str, bool)>,
    content: impl FnOnce(&mut Ui) -> R,
) -> egui::ModalResponse<R> {
    let palette = Preferences::current(ctx).theme.palette();
    let viewport = ctx.content_rect().size();
    let width = preferred_width.min((viewport.x - 84.0).max(220.0));
    let animation = motion::frame(ctx, id);
    Modal::new(Id::new(id))
        .area(
            Modal::default_area(Id::new(id))
                .anchor(egui::Align2::CENTER_CENTER, animation.offset)
                .fade_in(false),
        )
        .backdrop_color(Color32::from_black_alpha(100).gamma_multiply(animation.opacity))
        .frame(
            Frame::new()
                .fill(palette.surface.gamma_multiply(animation.opacity))
                .corner_radius(14)
                .inner_margin(18)
                .stroke(Stroke::new(
                    1.0_f32,
                    palette.border.gamma_multiply(animation.opacity),
                )),
        )
        .show(ctx, |ui| {
            ui.multiply_opacity(animation.opacity);
            if animation.closing {
                ui.visuals_mut().disabled_alpha = 1.0;
                ui.disable();
            }
            ui.set_width(width);
            // Changing the height resets the layout cursor. Size the dialog before its header.
            if matches!(id, SETTINGS_DIALOG | TASK_DIALOG) {
                ui.set_max_height(viewport.y - 76.0);
            }
            if let Some((title, can_close)) = title {
                let close = Text::Close.get(Preferences::current(ctx).language);
                let clicked = ui
                    .horizontal(|ui| {
                        ui.heading(title);
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            ui.add_enabled(
                                can_close,
                                Button::new(RichText::new("×").size(22.0))
                                    .min_size(egui::vec2(27.0, 27.0)),
                            )
                            .on_hover_text(close)
                            .clicked()
                        })
                        .inner
                    })
                    .inner;
                if clicked {
                    ui.close();
                }
                ui.separator();
            }
            let header_height = if title.is_some() { 38.0 } else { 0.0 };
            let content_height = (viewport.y - 76.0 - header_height).max(160.0);
            let result = ScrollArea::vertical()
                .id_salt("dialog-content")
                .max_height(content_height)
                .auto_shrink([false, true])
                .show(ui, content)
                .inner;
            if season::today(Preferences::current(ctx).language) == Some(Holiday::Winter) {
                season::lights(
                    &ui.painter().with_clip_rect(ctx.content_rect()),
                    ui.min_rect().expand(13.),
                    true,
                );
            }
            result
        })
}

fn board_scroll_source() -> egui::scroll_area::ScrollSource {
    egui::scroll_area::ScrollSource {
        drag: false,
        ..egui::scroll_area::ScrollSource::ALL
    }
}

fn primary(palette: Palette, label: &str) -> Button<'_> {
    Button::new(RichText::new(label).color(palette.on_accent).strong())
        .fill(palette.accent)
        .corner_radius(8)
        .min_size(egui::vec2(0.0, 32.0))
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

fn workspace_margin(ctx: &Context) -> Margin {
    let size = ctx.content_rect().size();
    let horizontal = if size.x >= 1500.0 {
        28
    } else if size.x >= 1050.0 {
        22
    } else {
        14
    };
    let vertical = if size.y >= 750.0 { 20 } else { 12 };
    Margin::symmetric(horizontal, vertical)
}

fn lane_width(available: f32) -> f32 {
    let count = Status::ALL.len() as f32;
    ((available - LANE_GAP * (count - 1.0) - 2.0) / count)
        .floor()
        .max(172.0)
}

fn lane_heading(ui: &mut Ui, status: Status, count: usize, language: Language, palette: Palette) {
    let (tint, ink) = palette.status(status);
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 5.;
        let (mark, _) = ui.allocate_exact_size(egui::vec2(4., 17.), Sense::hover());
        ui.painter().rect_filled(mark, 2., ink);
        let title = status.label(language);
        let number = count.to_string();
        let count_width = 15.0 + 7.0 * number.len() as f32;
        let title_width =
            (ui.available_width() - count_width - ui.spacing().item_spacing.x).max(32.0);
        ui.add_sized(
            [title_width, 22.0],
            egui::Label::new(RichText::new(title).size(13.0).color(palette.ink).strong())
                .truncate(),
        )
        .on_hover_text(title);
        Frame::new()
            .fill(tint)
            .corner_radius(6)
            .inner_margin(Margin::symmetric(6, 3))
            .show(ui, |ui| {
                ui.label(RichText::new(number).size(11.0).color(ink).strong());
            });
    });
}

fn card(
    ui: &mut Ui,
    task: &Task,
    users: &std::collections::BTreeMap<String, User>,
    today: NaiveDate,
    draggable: bool,
) -> egui::Response {
    let preferences = Preferences::current(ui.ctx());
    let language = preferences.language;
    let palette = preferences.theme.palette();
    let width = ui.available_width();
    let mut frame = Frame::new()
        .fill(palette.surface)
        .stroke(Stroke::new(1.0_f32, palette.border))
        .corner_radius(10)
        .inner_margin(Margin::symmetric(10, 9))
        .begin(ui);
    let content = &mut frame.content_ui;
    content.set_width(width - 22.0);
    content.spacing_mut().item_spacing.y = 7.0;
    content.horizontal(|ui| {
        ui.label(
            RichText::new(format!("#{:03}", task.id))
                .size(10.0)
                .color(palette.muted)
                .strong(),
        );
        if !task.comments.is_empty() {
            let comments = Text::CommentCount.format(language, &[&task.comments.len()]);
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                ui.add(
                    egui::Label::new(RichText::new(&comments).size(10.0).color(palette.muted))
                        .truncate(),
                )
                .on_hover_text(&comments);
            });
        }
    });
    content.add(egui::Label::new(RichText::new(&task.title).size(15.0).strong()).wrap());
    if let Some(reason) = &task.blocked {
        Frame::new()
            .fill(palette.today)
            .inner_margin(Margin::symmetric(7, 5))
            .corner_radius(6)
            .show(content, |ui| {
                ui.set_width(ui.available_width());
                ui.label(
                    RichText::new(Text::TaskBlocked.get(language))
                        .size(11.)
                        .strong()
                        .color(palette.danger),
                );
                ui.add(egui::Label::new(RichText::new(reason).size(12.)).truncate())
                    .on_hover_text(reason);
            });
    }
    if !task.checklist.is_empty() {
        let total = task.checklist.len();
        let done = task.checklist.iter().filter(|item| item.done).count();
        let color = if done == total {
            palette.success
        } else {
            palette.accent
        };
        content.horizontal(|ui| {
            ui.label(
                RichText::new(format!("{done} / {total}"))
                    .size(11.)
                    .color(color)
                    .strong(),
            );
            ui.add(
                egui::ProgressBar::new(done as f32 / total as f32)
                    .desired_width(ui.available_width())
                    .desired_height(5.)
                    .fill(color),
            );
        });
    }
    if let Some(deadline) = task.deadline {
        let exact = Text::DueBy.format(language, &[&calendar::display_date(deadline, language)]);
        let days = (deadline - today).num_days();
        let (label, ink, tint) = match (task.status, days) {
            (Status::Done, _) => (exact.clone(), palette.muted, palette.input),
            (_, ..0) => (
                calendar::remaining(deadline, today, language),
                palette.danger,
                palette.today,
            ),
            (_, 0) => (
                Text::TodayButton.get(language).to_owned(),
                palette.accent,
                palette.selection,
            ),
            (_, 1) => (
                Text::DueTomorrow.get(language).to_owned(),
                palette.accent,
                palette.selection,
            ),
            _ => (exact.clone(), palette.muted, palette.input),
        };
        Frame::new()
            .fill(tint)
            .corner_radius(6)
            .inner_margin(Margin::symmetric(6, 3))
            .show(content, |ui| {
                ui.label(RichText::new(label).size(11.).color(ink).strong());
            })
            .response
            .on_hover_text(exact);
    }
    let assignee = task
        .assignee
        .as_deref()
        .map(|id| user_name(id, users))
        .unwrap_or(Text::Unassigned.get(language));
    content.horizontal(|ui| {
        if task.assignee.is_some() {
            let (avatar, _) = ui.allocate_exact_size(egui::Vec2::splat(21.), Sense::hover());
            let (fill, ink) = palette.status(task.status);
            ui.painter().circle_filled(avatar.center(), 10., fill);
            let initial = assignee
                .chars()
                .next()
                .unwrap_or('?')
                .to_uppercase()
                .to_string();
            ui.painter().text(
                avatar.center(),
                egui::Align2::CENTER_CENTER,
                initial,
                egui::FontId::proportional(11.),
                ink,
            );
        }
        ui.add(egui::Label::new(RichText::new(assignee).size(12.).color(palette.muted)).truncate())
            .on_hover_text(assignee);
    });
    let sense = if draggable {
        Sense::click_and_drag()
    } else {
        Sense::click()
    };
    let surface = frame.allocate_space(ui);
    let response = ui
        .interact(surface.rect, Id::new(("task-card", task.id)), sense)
        .on_hover_cursor(egui::CursorIcon::PointingHand);
    let pressed = draggable
        && response.is_pointer_button_down_on()
        && ui.input(|input| input.pointer.primary_down());
    if draggable && response.drag_started_by(egui::PointerButton::Primary) {
        let origin = ui
            .input(|input| input.pointer.press_origin())
            .unwrap_or(surface.rect.center());
        response.dnd_set_drag_payload(Drag {
            task: task.id,
            revision: task.revision,
            size: surface.rect.size(),
            grab_offset: origin - surface.rect.min,
        });
    }
    let active =
        egui::DragAndDrop::payload::<Drag>(ui.ctx()).is_some_and(|drag| drag.task == task.id);
    if pressed && !response.dragged() && !active {
        paint_drag_preview(
            ui.ctx(),
            task,
            surface.rect.translate(egui::vec2(5.0, 6.0)),
            palette,
        );
    }
    let highlight = ui
        .ctx()
        .animate_bool(response.id.with("card-hover"), response.hovered());
    frame.frame.stroke.color = palette.border.lerp_to_gamma(palette.accent, highlight);
    if pressed || active {
        frame.frame.fill = palette.input;
        frame.frame.stroke.color = palette.accent.gamma_multiply(0.55);
    }
    if task.blocked.is_some() {
        frame.frame.stroke.color = palette.danger;
    }
    frame.paint(ui);
    response
}

fn paint_drag_preview(ctx: &Context, task: &Task, rect: egui::Rect, palette: Palette) {
    ctx.set_cursor_icon(egui::CursorIcon::Grabbing);
    let painter = ctx
        .layer_painter(egui::LayerId::new(
            egui::Order::Tooltip,
            Id::new("task-drag-preview"),
        ))
        .with_clip_rect(ctx.content_rect());
    painter.rect_filled(
        rect.translate(egui::vec2(0.0, 5.0)),
        10,
        Color32::from_black_alpha(28),
    );
    painter.rect(
        rect,
        10,
        palette.surface.gamma_multiply(0.78),
        Stroke::new(1.5_f32, palette.accent.gamma_multiply(0.82)),
        egui::StrokeKind::Inside,
    );
    let content = rect.shrink2(egui::vec2(11.0, 9.0));
    let painter = painter.with_clip_rect(content);
    painter.text(
        content.min,
        egui::Align2::LEFT_TOP,
        format!("#{:03}", task.id),
        egui::FontId::proportional(11.0),
        palette.muted,
    );
    let title = painter.layout(
        task.title.clone(),
        egui::FontId::proportional(14.0),
        palette.ink,
        content.width(),
    );
    painter.galley(content.min + egui::vec2(0.0, 17.0), title, palette.ink);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn deadline_filters_handle_year_boundaries_and_finished_tasks() {
        let today = NaiveDate::from_ymd_opt(2026, 12, 31).unwrap();
        let friday = today.succ_opt().unwrap();
        let monday = today + chrono::Days::new(4);
        for filter in [
            DeadlineFilter::Overdue,
            DeadlineFilter::Today,
            DeadlineFilter::ThisWeek,
        ] {
            assert!(!filter.includes(Status::Doing, None, today));
            assert!(!filter.includes(Status::Done, today.pred_opt(), today));
        }
        assert!(DeadlineFilter::All.includes(Status::Done, None, today));
        assert!(DeadlineFilter::Overdue.includes(Status::Doing, today.pred_opt(), today));
        assert!(!DeadlineFilter::Overdue.includes(Status::Doing, Some(today), today));
        assert!(DeadlineFilter::Today.includes(Status::Doing, Some(today), today));
        assert!(DeadlineFilter::ThisWeek.includes(Status::Doing, Some(friday), today));
        assert!(!DeadlineFilter::ThisWeek.includes(Status::Doing, Some(monday), today));
    }

    #[test]
    fn board_lanes_align_at_widescreen_and_compact_sizes() {
        let today = NaiveDate::from_ymd_opt(2026, 11, 30).unwrap();
        let now = Local::now();
        let actor = User {
            id: "lead".into(),
            name: "Stolz".into(),
            role: Role::Lead,
        };
        let mut board = Board::default();
        for (index, status) in Status::ALL.into_iter().enumerate() {
            let id = index as u64 + 1;
            board.tasks.insert(
                id,
                Task {
                    id,
                    title: "Aufgabe mit einem längeren Titel für die Board-Ansicht".into(),
                    description: String::new(),
                    author: actor.name.clone(),
                    time: now.timestamp(),
                    status,
                    assignee: Some(actor.id.clone()),
                    deadline: Some(today),
                    revision: id,
                    comments: Vec::new(),
                    blocked: (status == Status::Doing).then(|| "Warten auf Freigabe".into()),
                    checklist: vec![crate::board::CheckItem {
                        id: 42,
                        text: "Entwurf".into(),
                        done: true,
                    }],
                    history: Vec::new(),
                },
            );
        }
        let update = Update {
            account: Some(actor.id.clone()),
            startup: Ok(Startup::Ready),
            users: Ok([(actor.id.clone(), actor.clone())].into()),
            accounts_revision: None,
            users_without_login: Default::default(),
            board: board.into(),
            sync_error: None,
            saved: None,
            account_saved: None,
            session_changed: false,
        };

        for (size, theme, all_fit) in [
            ([960.0, 540.0], Theme::Light, true),
            ([1280.0, 720.0], Theme::Dark, true),
            ([1152.0, 648.0], Theme::Alucard, true),
            ([1920.0, 1080.0], Theme::Light, true),
            ([1440.0, 900.0], Theme::Dracula, true),
            ([1920.0, 1200.0], Theme::Dark, true),
            ([760.0, 520.0], Theme::Light, false),
        ] {
            let ctx = Context::default();
            let preferences = Preferences {
                theme,
                language: Language::German,
                ..Preferences::default()
            };
            let mut app = App::new(ctx.clone(), Err(Text::NoAppFolder.into()), preferences);
            let viewport = egui::Rect::from_min_size(egui::Pos2::ZERO, size.into());
            let mut draw = |events| {
                ctx.run(
                    egui::RawInput {
                        screen_rect: Some(viewport),
                        events,
                        ..Default::default()
                    },
                    |ctx| {
                        egui::TopBottomPanel::top("header").show(ctx, |ui| {
                            app.header(ui, &actor, &update, today);
                        });
                        egui::CentralPanel::default()
                            .frame(Frame::new().inner_margin(workspace_margin(ctx)))
                            .show(ctx, |ui| app.board(ui, &update.board, &update, &actor, now));
                    },
                )
            };
            let _ = draw(Vec::new());
            let output = draw(Vec::new());
            let label_pos = |label| {
                output.shapes.iter().find_map(|shape| match &shape.shape {
                    egui::Shape::Text(text) if text.galley.text() == label => {
                        Some(text.visual_bounding_rect().center())
                    }
                    _ => None,
                })
            };
            if all_fit {
                let reset = label_pos(Text::ResetFilters.get(Language::German)).unwrap();
                let blocked = label_pos(Text::FilterBlocked.get(Language::German)).unwrap();
                assert!(reset.x > blocked.x && viewport.contains(reset));
                assert!(label_pos("1 / 1").is_some());
                assert!(label_pos("Warten auf Freigabe").is_some());
            }
            let gear =
                label_pos("⚙").unwrap_or_else(|| panic!("{size:?}: settings icon is missing"));
            let sign_out = label_pos(Text::SignOut.get(Language::German)).unwrap();
            assert!(gear.x < sign_out.x && (gear.y - sign_out.y).abs() < 6.0);
            let event_title = format!("#001 {}", update.board.tasks[&1].title);
            assert!(
                output.shapes.iter().any(|shape| {
                    matches!(&shape.shape, egui::Shape::Text(text)
                    if text.galley.text() == event_title
                        && !text.galley.elided
                        && shape.clip_rect.contains_rect(text.visual_bounding_rect()))
                }),
                "{size:?}: upcoming title must be fully visible"
            );
            let painted = |radius, fill| {
                output
                    .shapes
                    .iter()
                    .filter_map(move |shape| match &shape.shape {
                        egui::Shape::Rect(rect)
                            if rect.corner_radius.nw == radius && rect.fill == fill =>
                        {
                            Some(rect.rect)
                        }
                        _ => None,
                    })
            };
            let lanes: Vec<_> = painted(12, theme.palette().input).collect();
            assert!(lanes.len() >= 4, "{size:?}: {lanes:?}");
            for pair in lanes.windows(2) {
                let [left, right] = pair else { unreachable!() };
                assert!(
                    (left.width() - right.width()).abs() < 1.0,
                    "{size:?}: {pair:?}"
                );
                assert!((left.top() - right.top()).abs() < 1.0, "{size:?}: {pair:?}");
                assert!(
                    (left.bottom() - right.bottom()).abs() < 1.0,
                    "{size:?}: {pair:?}"
                );
                assert!(left.right() < right.left(), "{size:?}: {pair:?}");
            }
            assert!(
                lanes[0].bottom() <= viewport.bottom(),
                "{size:?}: {lanes:?}"
            );
            if all_fit {
                assert_eq!(lanes.len(), Status::ALL.len(), "{size:?}: {lanes:?}");
                assert!(
                    viewport.contains_rect(*lanes.last().unwrap()),
                    "{size:?}: {lanes:?}"
                );
            }
            if size == [1280.0, 720.0] {
                let assigned_card = painted(10, theme.palette().surface)
                    .find(|rect| lanes[1].contains_rect(*rect))
                    .unwrap();
                let from = assigned_card.center();
                let to = lanes[2].center();
                let press = |pos, pressed| egui::Event::PointerButton {
                    pos,
                    pressed,
                    button: egui::PointerButton::Primary,
                    modifiers: egui::Modifiers::NONE,
                };
                let _ = draw(vec![egui::Event::PointerMoved(from)]);
                let preview = |output: &egui::FullOutput| {
                    output.shapes.iter().find_map(|shape| match &shape.shape {
                        egui::Shape::Rect(rect)
                            if rect.corner_radius.nw == 10
                                && rect.fill == theme.palette().surface.gamma_multiply(0.78) =>
                        {
                            Some(rect.rect)
                        }
                        _ => None,
                    })
                };
                let held = draw(vec![press(from, true)]);
                assert!(preview(&held).is_some());
                let _ = draw(vec![egui::Event::PointerMoved(
                    from + egui::vec2(12.0, 0.0),
                )]);
                let moved = draw(vec![egui::Event::PointerMoved(to)]);
                assert!(preview(&moved).unwrap().center().distance(to) < 2.0);
                let cancelled = draw(vec![egui::Event::Key {
                    key: egui::Key::Escape,
                    physical_key: None,
                    pressed: true,
                    repeat: false,
                    modifiers: egui::Modifiers::NONE,
                }]);
                assert!(preview(&cancelled).is_none());
                let _ = draw(vec![press(to, false)]);

                let _ = draw(vec![egui::Event::PointerMoved(from)]);
                let _ = draw(vec![press(from, true)]);
                let _ = draw(vec![egui::Event::PointerMoved(
                    from + egui::vec2(12.0, 0.0),
                )]);
                let moved = draw(vec![egui::Event::PointerMoved(to)]);
                assert!(preview(&moved).is_some());
                let released = draw(vec![press(to, false)]);
                assert!(preview(&released).is_none());
                assert!(matches!(app.pending, Some(AfterSave::Board)));
            }
        }
    }

    #[test]
    fn settings_fit_at_minimum_window_height_in_all_languages() {
        for language in Language::ALL {
            let ctx = Context::default();
            let prefs = Preferences {
                language,
                ..Default::default()
            };
            let mut app = App::new(ctx.clone(), Err(Text::NoAppFolder.into()), prefs);
            let viewport = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(940., 480.));
            let mut draw = || {
                ctx.run(
                    egui::RawInput {
                        screen_rect: Some(viewport),
                        ..Default::default()
                    },
                    |ctx| app.settings_modal(ctx),
                )
            };
            draw();
            let output = draw();
            let bounds = |label: &str| {
                output
                    .shapes
                    .iter()
                    .find_map(|item| match &item.shape {
                        egui::Shape::Text(t) if t.galley.text() == label => {
                            Some(t.visual_bounding_rect())
                        }
                        _ => None,
                    })
                    .unwrap()
            };
            let header_bottom = bounds(Text::Settings.get(language))
                .bottom()
                .max(bounds("×").bottom());
            let theme = bounds(Text::Theme.get(language));
            assert!(
                theme.top() >= header_bottom + 10.,
                "{language:?}: {header_bottom} {theme:?}"
            );
            for choice in Theme::ALL {
                assert!(bounds(choice.name(language)).top() >= theme.bottom() + 8.);
            }
            for label in [
                Text::ReducedMotion,
                Text::CreatedBy,
                Text::ProjectGitHub,
                Text::Dracula,
                Text::Alucard,
                Text::Version,
                Text::License,
            ] {
                assert!(output.shapes.iter().any(|item| matches!(&item.shape,
                    egui::Shape::Text(t) if t.galley.text().starts_with(label.get(language))
                    && !t.galley.elided
                    && item.clip_rect.intersect(viewport).contains_rect(t.visual_bounding_rect())
                )), "{language:?} {label:?}");
            }
        }
    }

    #[test]
    fn settings_moves_from_the_button_and_fades_back_on_escape() {
        let ctx = Context::default();
        let mut app = App::new(
            ctx.clone(),
            Err(Text::NoAppFolder.into()),
            Preferences::default(),
        );
        let viewport = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(1024.0, 720.0));
        let mut draw = |time, events| {
            ctx.run(
                egui::RawInput {
                    screen_rect: Some(viewport),
                    time: Some(time),
                    events,
                    ..Default::default()
                },
                |ctx| {
                    egui::CentralPanel::default().show(ctx, |ui| app.settings_button(ui));
                    if app.settings_open {
                        app.settings_modal(ctx);
                    }
                },
            )
        };
        let first = draw(0.0, Vec::new());
        let origin = first
            .shapes
            .iter()
            .find_map(|shape| match &shape.shape {
                egui::Shape::Text(text) if text.galley.text() == "⚙" => {
                    Some(text.visual_bounding_rect().center())
                }
                _ => None,
            })
            .unwrap();
        let click = |pressed| egui::Event::PointerButton {
            pos: origin,
            pressed,
            button: egui::PointerButton::Primary,
            modifiers: egui::Modifiers::NONE,
        };
        let _ = draw(0.02, vec![egui::Event::PointerMoved(origin), click(true)]);
        let _ = draw(0.04, vec![click(false)]);
        let panel = |output: &egui::FullOutput| {
            output.shapes.iter().find_map(|shape| match &shape.shape {
                egui::Shape::Rect(rect) if rect.corner_radius.nw == 14 => {
                    Some((rect.rect.center(), rect.fill.a()))
                }
                _ => None,
            })
        };
        let early = panel(&draw(0.10, Vec::new())).unwrap();
        let settled_frame = draw(0.31, Vec::new());
        assert!(settled_frame.shapes.iter().any(|item| matches!(
            &item.shape, egui::Shape::Text(t) if t.galley.text() == format!("Версия {DISPLAY_VERSION}")
        )));
        assert!(settled_frame.shapes.iter().any(|item| matches!(
            &item.shape, egui::Shape::Text(t) if t.galley.text() == "Лицензия AGPL v3"
        )));
        let settled = panel(&settled_frame).unwrap();
        assert!(early.0.distance(origin) < settled.0.distance(origin));
        assert!(early.1 < settled.1);
        let _ = draw(
            0.35,
            vec![egui::Event::Key {
                key: egui::Key::Escape,
                physical_key: None,
                pressed: true,
                repeat: false,
                modifiers: egui::Modifiers::NONE,
            }],
        );
        let closing = panel(&draw(0.45, Vec::new())).unwrap();
        assert!(closing.0.distance(origin) < settled.0.distance(origin));
        assert!(closing.1 < settled.1);
        let _ = draw(0.54, Vec::new());
        assert!(!app.settings_open);
    }

    #[test]
    fn april_button_plays_gif_without_starting_a_session() {
        let ctx = Context::default();
        let mut app = App::new(
            ctx.clone(),
            Err(Text::NoAppFolder.into()),
            Preferences::default(),
        );
        let update = Update {
            account: None,
            startup: Ok(Startup::Ready),
            users: Ok(Default::default()),
            accounts_revision: None,
            users_without_login: Default::default(),
            board: Default::default(),
            sync_error: None,
            saved: None,
            account_saved: None,
            session_changed: false,
        };
        let draw = |app: &mut App, events| {
            let frame = ctx.run(
                egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(
                        egui::Pos2::ZERO,
                        egui::vec2(1152., 648.),
                    )),
                    events,
                    ..Default::default()
                },
                |ctx| {
                    egui::CentralPanel::default()
                        .show(ctx, |ui| app.show_sign_in(ui, Some(&update)));
                },
            );
            frame.shapes.iter().find_map(|item| match &item.shape {
                egui::Shape::Text(t) if t.galley.text() == "Войти без данных" => {
                    Some(t.visual_bounding_rect().center())
                }
                _ => None,
            })
        };
        app.style_date = NaiveDate::from_ymd_opt(2027, 3, 31).unwrap();
        draw(&mut app, vec![]);
        assert!(draw(&mut app, vec![]).is_none());
        app.style_date = app.style_date.succ_opt().unwrap();
        draw(&mut app, vec![]);
        let pos = draw(&mut app, vec![]).unwrap();
        for pressed in [true, false] {
            draw(
                &mut app,
                vec![
                    egui::Event::PointerMoved(pos),
                    egui::Event::PointerButton {
                        pos,
                        button: egui::PointerButton::Primary,
                        pressed,
                        modifiers: egui::Modifiers::NONE,
                    },
                ],
            );
        }
        assert!(!app.session_pending);
        let animation = app.rickroll.as_mut().unwrap();
        assert!(animation.frames.len() > 1);
        let _ = ctx.run(
            egui::RawInput {
                time: Some(animation.next_frame + 0.1),
                ..Default::default()
            },
            |ctx| {
                egui::CentralPanel::default().show(ctx, |ui| animation.show(ui));
            },
        );
        assert_eq!(animation.index, 1);
        Preferences {
            reduced_motion: true,
            ..Preferences::default()
        }
        .install(&ctx);
        assert_eq!(Rickroll::new(&ctx).frames.len(), 1);
    }

    #[test]
    fn sign_in_form_is_centered_in_the_work_area() {
        let ctx = Context::default();
        let mut app = App::new(
            ctx.clone(),
            Err(Text::NoAppFolder.into()),
            Preferences::default(),
        );
        let mut update = Update {
            account: None,
            startup: Ok(Startup::Ready),
            users: Ok(Default::default()),
            accounts_revision: None,
            users_without_login: Default::default(),
            board: Default::default(),
            sync_error: None,
            saved: None,
            account_saved: None,
            session_changed: false,
        };

        for (size, startup, button_text) in [
            ([1320.0, 790.0], Startup::Ready, Text::SignIn),
            (
                [760.0, 520.0],
                Startup::New { reset: true },
                Text::CreateLead,
            ),
        ] {
            update.startup = Ok(startup);
            let mut bounds = egui::Rect::NOTHING;
            let mut painted_form = None;
            let mut button = None;
            let mut label = None;
            let mut logo = None;
            for _ in 0..3 {
                let frame = ctx.run(
                    egui::RawInput {
                        screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, size.into())),
                        ..Default::default()
                    },
                    |ctx| {
                        egui::CentralPanel::default()
                            .frame(Frame::new().inner_margin(workspace_margin(ctx)))
                            .show(ctx, |ui| {
                                bounds = ui.max_rect();
                                app.show_sign_in(ui, Some(&update));
                            });
                    },
                );
                painted_form = frame.shapes.iter().find_map(|shape| match &shape.shape {
                    egui::Shape::Rect(rect) if rect.corner_radius.nw == 12 => Some(rect.rect),
                    _ => None,
                });
                button = frame.shapes.iter().find_map(|shape| match &shape.shape {
                    egui::Shape::Rect(rect)
                        if rect.corner_radius.nw == 8 && rect.rect.width() > 250.0 =>
                    {
                        Some(rect.rect)
                    }
                    _ => None,
                });
                logo = frame.shapes.iter().find_map(|shape| match &shape.shape {
                    egui::Shape::Text(text) if text.galley.text() == BRAND_NAME => {
                        Some(text.visual_bounding_rect())
                    }
                    _ => None,
                });
                label = frame.shapes.iter().find_map(|shape| match &shape.shape {
                    egui::Shape::Text(text)
                        if text.galley.text() == button_text.get(Language::Russian) =>
                    {
                        Some(text.galley.rect.translate(text.pos.to_vec2()))
                    }
                    _ => None,
                });
            }
            let form = painted_form.expect("The sign-in card is visible");
            assert!(bounds.contains_rect(form));
            assert!(
                bounds.center().distance(form.center()) < 8.0,
                "{startup:?}: form {form:?}, work area {bounds:?}"
            );
            let logo = logo.unwrap();
            assert!((logo.center().x - bounds.center().x).abs() < 8.0);
            let button = button.unwrap();
            let label = label.unwrap();
            assert!(
                button.center().distance(label.center()) < 2.0,
                "{button:?} {label:?}"
            );
        }
    }

    #[test]
    fn sign_in_error_keeps_the_card_in_place() {
        let ctx = Context::default();
        let mut app = App::new(
            ctx.clone(),
            Err(Text::NoAppFolder.into()),
            Preferences::default(),
        );
        let update = Update {
            account: None,
            startup: Ok(Startup::Ready),
            users: Err(Text::WrongLogin.into()),
            accounts_revision: None,
            users_without_login: Default::default(),
            board: Default::default(),
            sync_error: None,
            saved: None,
            account_saved: None,
            session_changed: true,
        };
        let viewport = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(760.0, 520.0));
        let mut baseline = None;
        for frame in 0..20 {
            if frame == 4 {
                app.session_pending = true;
            } else if frame == 5 {
                app.session_pending = false;
                app.error = update.users.as_ref().err().cloned();
            }
            let output = ctx.run(
                egui::RawInput {
                    screen_rect: Some(viewport),
                    ..Default::default()
                },
                |ctx| {
                    egui::CentralPanel::default()
                        .frame(Frame::new().inner_margin(workspace_margin(ctx)))
                        .show(ctx, |ui| app.show_sign_in(ui, Some(&update)));
                },
            );
            if frame < 3 {
                continue;
            }
            let card = output
                .shapes
                .iter()
                .find_map(|shape| match &shape.shape {
                    egui::Shape::Rect(rect) if rect.corner_radius.nw == 12 => Some(rect.rect),
                    _ => None,
                })
                .expect("The sign-in card must stay visible");
            let initial = baseline.get_or_insert(card);
            assert!(
                card.min.distance(initial.min) < 2.0 && card.max.distance(initial.max) < 2.0,
                "frame {frame}: {card:?} moved from {initial:?}"
            );
            if frame >= 5 {
                assert!(output.shapes.iter().any(
                    |shape| matches!(&shape.shape, egui::Shape::Text(text)
                    if text.galley.text() == Text::WrongLogin.get(Language::Russian)
                    && shape.clip_rect.contains_rect(text.visual_bounding_rect()))
                ));
            }
        }
    }

    #[test]
    fn settings_users_and_calendar_close_at_the_upper_right() {
        let actor = User {
            id: "lead".into(),
            name: "Ирина".into(),
            role: Role::Lead,
        };
        let update = Update {
            account: Some(actor.id.clone()),
            startup: Ok(Startup::Ready),
            users: Ok([(actor.id.clone(), actor.clone())].into()),
            accounts_revision: Some([0; 24]),
            users_without_login: Default::default(),
            board: Default::default(),
            sync_error: None,
            saved: None,
            account_saved: None,
            session_changed: false,
        };
        let today = NaiveDate::from_ymd_opt(2026, 11, 30).unwrap();
        for dialog in [Text::Settings, Text::Users, Text::Calendar] {
            let ctx = Context::default();
            let mut app = App::new(
                ctx.clone(),
                Err(Text::NoAppFolder.into()),
                Preferences::default(),
            );
            app.settings_open = dialog == Text::Settings;
            app.manage_users = dialog == Text::Users;
            if dialog == Text::Calendar {
                app.calendar = Some(Calendar::new(today));
            }
            let mut draw = |events| {
                ctx.run(
                    egui::RawInput {
                        screen_rect: Some(egui::Rect::from_min_size(
                            egui::Pos2::ZERO,
                            egui::vec2(760.0, 520.0),
                        )),
                        events,
                        ..Default::default()
                    },
                    |ctx| match dialog {
                        Text::Settings => app.settings_modal(ctx),
                        Text::Users => app.users_modal(ctx, &update),
                        Text::Calendar => app.calendar_modal(ctx, &update, &actor, today),
                        _ => unreachable!(),
                    },
                )
            };
            let _ = draw(Vec::new());
            let output = draw(Vec::new());
            let label_position = |label| {
                output.shapes.iter().find_map(|shape| match &shape.shape {
                    egui::Shape::Text(text) if text.galley.text() == label => {
                        Some(text.visual_bounding_rect().center())
                    }
                    _ => None,
                })
            };
            let close = label_position("×").unwrap();
            let heading = label_position(dialog.get(Language::Russian)).unwrap();
            assert!(close.x > heading.x && (close.y - heading.y).abs() < 6.0);
            assert!(label_position(Text::Close.get(Language::Russian)).is_none());
            if dialog == Text::Users {
                let user = label_position(actor.name.as_str()).unwrap();
                let add = label_position(Text::AddUser.get(Language::Russian)).unwrap();
                assert!(output.shapes.iter().any(|shape| matches!(&shape.shape,
                    egui::Shape::LineSegment { points, .. }
                        if points[0].y == points[1].y && points[0].y > user.y && points[0].y < add.y
                )));
            }
            let click = |pressed| egui::Event::PointerButton {
                pos: close,
                pressed,
                button: egui::PointerButton::Primary,
                modifiers: egui::Modifiers::NONE,
            };
            let _ = draw(vec![egui::Event::PointerMoved(close), click(true)]);
            let _ = draw(vec![click(false)]);
            assert!(!app.settings_open && !app.manage_users && app.calendar.is_none());
        }
    }
}
