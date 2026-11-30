use std::collections::{BTreeMap, BTreeSet};

use chrono::{DateTime, Datelike, Local, Months, NaiveDate, NaiveTime, TimeZone};
use eframe::egui::{
    Button, ComboBox, Frame, Grid, Label, Margin, RichText, ScrollArea, Stroke, TextEdit, Ui,
};

use crate::{
    board::{Action, Board, Reminder, ReminderRecipient, Result, Status, Task, User},
    i18n::{Language, Text},
    preferences::Preferences,
};

const MONTHS: [Text; 12] = [
    Text::January,
    Text::February,
    Text::March,
    Text::April,
    Text::May,
    Text::June,
    Text::July,
    Text::August,
    Text::September,
    Text::October,
    Text::November,
    Text::December,
];
const WEEKDAYS: [Text; 7] = [
    Text::Monday,
    Text::Tuesday,
    Text::Wednesday,
    Text::Thursday,
    Text::Friday,
    Text::Saturday,
    Text::Sunday,
];

type DatedReminder<'a> = (u64, &'a Reminder, DateTime<Local>);

pub struct Calendar {
    month: NaiveDate,
    selected: NaiveDate,
    reminder_text: String,
    reminder_time: String,
    recipient: Option<ReminderRecipient>,
}

pub enum Selection {
    OpenTask(u64, eframe::egui::Pos2),
    Save(Action),
}

impl Calendar {
    pub fn new(date: NaiveDate) -> Self {
        Self {
            month: month_start(date),
            selected: date,
            reminder_text: String::new(),
            reminder_time: "09:00".into(),
            recipient: None,
        }
    }

    pub fn show(
        &mut self,
        ui: &mut Ui,
        board: &Board,
        actor: &User,
        users: &BTreeMap<String, User>,
        today: NaiveDate,
        can_save: bool,
    ) -> Option<Selection> {
        let reminders: Vec<_> = board
            .reminders
            .iter()
            .filter(|(_, reminder)| reminder.is_visible_to(&actor.id))
            .filter_map(|(&id, reminder)| Some((id, reminder, local_time(reminder.at)?)))
            .collect();
        let marked_days: BTreeSet<_> = board
            .tasks
            .values()
            .filter_map(|task| task.deadline)
            .chain(reminders.iter().map(|(_, _, time)| time.date_naive()))
            .collect();

        if ui.available_width() >= 650.0 {
            ui.columns(2, |columns| {
                self.month_panel(&mut columns[0], today, &marked_days);
                self.day_panel(&mut columns[1], board, actor, users, &reminders, can_save)
            })
        } else {
            self.month_panel(ui, today, &marked_days);
            ui.add_space(4.0);
            self.day_panel(ui, board, actor, users, &reminders, can_save)
        }
    }

    fn month_panel(&mut self, ui: &mut Ui, today: NaiveDate, marked_days: &BTreeSet<NaiveDate>) {
        let preferences = Preferences::current(ui.ctx());
        let tr = |key: Text| key.get(preferences.language);
        let palette = preferences.theme.palette();
        Frame::new()
            .fill(palette.input)
            .stroke(Stroke::new(1.0_f32, palette.border))
            .corner_radius(10)
            .inner_margin(Margin::same(8))
            .show(ui, |ui| {
                ui.horizontal(|ui| {
                    if ui.button("‹").on_hover_text(tr(Text::PrevMonth)).clicked() {
                        self.shift(false);
                    }
                    ui.strong(format!(
                        "{} {}",
                        tr(MONTHS[self.month.month0() as usize]),
                        self.month.year()
                    ));
                    if ui.button("›").on_hover_text(tr(Text::NextMonth)).clicked() {
                        self.shift(true);
                    }
                    if ui.button(tr(Text::TodayButton)).clicked() {
                        self.selected = today;
                        self.month = month_start(today);
                    }
                });
                let day_width = ((ui.available_width() - 24.0) / 7.0).clamp(28.0, 73.0);
                Grid::new("calendar-days")
                    .min_col_width(day_width)
                    .spacing([4.0, 5.0])
                    .show(ui, |ui| {
                        for day in WEEKDAYS {
                            ui.add_sized(
                                [day_width, 20.0],
                                Label::new(RichText::new(tr(day)).size(11.0).weak()),
                            );
                        }
                        ui.end_row();
                        let offset = self.month.weekday().num_days_from_monday();
                        let next_month = self.month.checked_add_months(Months::new(1)).unwrap();
                        let month_length = (next_month - self.month).num_days() as u32;
                        for cell in 0..(month_length + offset).div_ceil(7) * 7 {
                            if let Some(day) =
                                cell.checked_sub(offset).filter(|day| *day < month_length)
                            {
                                let date = self.month.with_day(day + 1).unwrap();
                                let has_events = marked_days.contains(&date);
                                let mark = if has_events { " •" } else { "" };
                                let mut label = RichText::new(format!("{}{mark}", date.day()));
                                if date == today {
                                    label = label.strong().color(palette.accent);
                                }
                                let mut button = Button::selectable(date == self.selected, label);
                                if date == today && has_events {
                                    button = button.fill(palette.today);
                                }
                                if ui
                                    .add_sized([day_width, 30.0], button.corner_radius(7))
                                    .clicked()
                                {
                                    self.selected = date;
                                }
                            } else {
                                ui.allocate_space(eframe::egui::vec2(day_width, 30.0));
                            }
                            if cell % 7 == 6 {
                                ui.end_row();
                            }
                        }
                    });
            });
    }

    fn day_panel(
        &mut self,
        ui: &mut Ui,
        board: &Board,
        actor: &User,
        users: &BTreeMap<String, User>,
        reminders: &[DatedReminder<'_>],
        can_save: bool,
    ) -> Option<Selection> {
        let preferences = Preferences::current(ui.ctx());
        let language = preferences.language;
        let tr = |key: Text| key.get(language);
        let palette = preferences.theme.palette();
        ui.label(
            RichText::new(display_date(self.selected, language))
                .size(17.0)
                .strong(),
        );
        let mut selection = None;
        ScrollArea::vertical()
            .id_salt("calendar-day")
            .max_height(148.0)
            .show(ui, |ui| {
                let mut has_items = false;
                for task in board
                    .tasks
                    .values()
                    .filter(|task| task.deadline == Some(self.selected))
                {
                    has_items = true;
                    let link = ui.link(format!(
                        "#{:03} {} · {}",
                        task.id,
                        task.title,
                        task.status.label(language)
                    ));
                    if link.clicked() {
                        selection = Some(Selection::OpenTask(task.id, link.rect.center()));
                    }
                }
                let mut day_reminders: Vec<_> = reminders
                    .iter()
                    .filter(|(_, _, time)| time.date_naive() == self.selected)
                    .collect();
                day_reminders.sort_by_key(|(id, _, time)| (time.timestamp(), *id));
                for (id, reminder, time) in day_reminders {
                    has_items = true;
                    ui.horizontal_wrapped(|ui| {
                        let pending = reminder.is_pending_for(&actor.id);
                        let label =
                            RichText::new(format!("{} · {}", time.format("%H:%M"), reminder.text));
                        ui.label(if pending {
                            label
                        } else {
                            label.strikethrough().weak()
                        });
                        if reminder.owner.is_none() {
                            ui.label(RichText::new(tr(Text::VisibleToAll)).weak());
                        }
                        if pending
                            && ui
                                .add_enabled(can_save, Button::new(tr(Text::Acknowledge)))
                                .clicked()
                        {
                            selection =
                                Some(Selection::Save(Action::AcknowledgeReminder { id: *id }));
                        }
                        if reminder.can_remove(&actor.id)
                            && ui
                                .add_enabled(can_save, Button::new(tr(Text::Delete)))
                                .clicked()
                        {
                            selection = Some(Selection::Save(Action::RemoveReminder { id: *id }));
                        }
                    });
                }
                if !has_items {
                    ui.label(RichText::new(tr(Text::EmptyDay)).weak());
                }
            });

        ui.separator();
        ui.strong(tr(Text::NewReminder));
        if actor.can_choose_reminder_recipient() {
            self.choose_recipient(ui, actor, users, can_save);
        } else {
            self.recipient = None;
        }
        let note_width = (ui.available_width() - 78.0).clamp(150.0, 260.0);
        ui.horizontal_wrapped(|ui| {
            ui.add_enabled(
                can_save,
                TextEdit::singleline(&mut self.reminder_time)
                    .desired_width(56.0)
                    .char_limit(5)
                    .hint_text(tr(Text::TimeHint)),
            );
            ui.add_enabled(
                can_save,
                TextEdit::singleline(&mut self.reminder_text)
                    .desired_width(note_width)
                    .char_limit(160)
                    .hint_text(tr(Text::ReminderPlaceholder)),
            );
            let at = NaiveTime::parse_from_str(self.reminder_time.trim(), "%H:%M")
                .ok()
                .and_then(|time| {
                    Local
                        .from_local_datetime(&self.selected.and_time(time))
                        .earliest()
                })
                .map(|time| time.timestamp());
            if ui
                .add_enabled(
                    can_save && !self.reminder_text.trim().is_empty() && at.is_some(),
                    Button::new(tr(Text::Add)),
                )
                .clicked()
                && let Some(at) = at
            {
                let text = self.reminder_text.trim().into();
                let action = match &self.recipient {
                    Some(recipient) => Action::ScheduleReminder {
                        text,
                        at,
                        recipient: recipient.clone(),
                    },
                    None => Action::AddReminder { text, at },
                };
                selection = Some(Selection::Save(action));
            }
            if at.is_none() && !self.reminder_text.trim().is_empty() {
                ui.label(RichText::new(tr(Text::InvalidLocalTime)).color(palette.danger));
            }
        });
        selection
    }

    pub fn reminder_saved(&mut self) {
        self.reminder_text.clear();
        self.recipient = None;
    }

    fn choose_recipient(
        &mut self,
        ui: &mut Ui,
        actor: &User,
        users: &BTreeMap<String, User>,
        can_save: bool,
    ) {
        let language = Preferences::current(ui.ctx()).language;
        let tr = |key: Text| key.get(language);
        if matches!(&self.recipient, Some(ReminderRecipient::User(id)) if !users.contains_key(id)) {
            self.recipient = None;
        }
        let label = match &self.recipient {
            None => tr(Text::Myself),
            Some(ReminderRecipient::Everyone) => tr(Text::Everyone),
            Some(ReminderRecipient::User(id)) => users[id].name.as_str(),
        };
        ui.add_enabled_ui(can_save, |ui| {
            ComboBox::from_id_salt("reminder-recipient")
                .selected_text(label)
                .show_ui(ui, |ui| {
                    ui.selectable_value(&mut self.recipient, None, tr(Text::Myself));
                    ui.selectable_value(
                        &mut self.recipient,
                        Some(ReminderRecipient::Everyone),
                        tr(Text::Everyone),
                    );
                    let mut recipients: Vec<_> =
                        users.values().filter(|user| user.id != actor.id).collect();
                    recipients.sort_by_key(|user| (&user.name, &user.id));
                    for user in recipients {
                        ui.selectable_value(
                            &mut self.recipient,
                            Some(ReminderRecipient::User(user.id.clone())),
                            &user.name,
                        );
                    }
                });
        });
    }

    fn shift(&mut self, forward: bool) {
        let month = if forward {
            self.month.checked_add_months(Months::new(1))
        } else {
            self.month.checked_sub_months(Months::new(1))
        };
        if let Some(month) = month.filter(|date| (1..=9999).contains(&date.year())) {
            self.selected = month;
            self.month = month;
        }
    }
}

pub fn parse_deadline(text: &str, language: Language) -> Result<Option<NaiveDate>> {
    let text = text.trim();
    if text.is_empty() {
        return Ok(None);
    }
    let invalid = || Text::InvalidDate.with(&[&Text::DateHint.get(language)]);
    if text.len() != 10 {
        return Err(invalid());
    }
    NaiveDate::parse_from_str(text, "%d.%m.%Y")
        .or_else(|_| NaiveDate::parse_from_str(text, "%d/%m/%Y"))
        .ok()
        .filter(|date| (1..=9999).contains(&date.year()))
        .map(Some)
        .ok_or_else(invalid)
}

pub fn display_date(date: NaiveDate, language: Language) -> String {
    date.format(language.date_format()).to_string()
}

pub fn remaining(deadline: NaiveDate, today: NaiveDate, language: Language) -> String {
    match (deadline - today).num_days() {
        0 => Text::Today.get(language).into(),
        1 => Text::Tomorrow.get(language).into(),
        -1 => Text::LateOneDay.get(language).into(),
        days if days > 1 => Text::InDays.format(language, &[&days]),
        days => Text::LateDays.format(language, &[&-days]),
    }
}

pub enum EventKind<'a> {
    Task(&'a Task),
    Reminder(&'a Reminder, NaiveTime),
}

pub struct UpcomingEvent<'a> {
    pub date: NaiveDate,
    pub kind: EventKind<'a>,
}

pub fn upcoming<'a>(board: &'a Board, user: &str, today: NaiveDate) -> Vec<UpcomingEvent<'a>> {
    let tasks = board
        .tasks
        .values()
        .filter(|task| task.status != Status::Done && task.assignee.as_deref() == Some(user))
        .filter_map(|task| {
            Some(UpcomingEvent {
                date: task.deadline?,
                kind: EventKind::Task(task),
            })
        });
    let reminders = board
        .reminders
        .values()
        .filter(|reminder| reminder.is_pending_for(user))
        .filter_map(|reminder| {
            let time = local_time(reminder.at)?;
            Some(UpcomingEvent {
                date: time.date_naive(),
                kind: EventKind::Reminder(reminder, time.time()),
            })
        });
    let mut events: Vec<_> = tasks.chain(reminders).collect();
    events.sort_by_key(|event| {
        let overdue = event.date < today;
        let day = event.date.num_days_from_ce();
        let (all_day, time) = match event.kind {
            EventKind::Task(_) => (true, NaiveTime::MIN),
            EventKind::Reminder(_, time) => (false, time),
        };
        (overdue, if overdue { -day } else { day }, all_day, time)
    });
    events
}

pub fn next_due<'a>(board: &'a Board, user: &str, now: i64) -> Option<(u64, &'a Reminder)> {
    board
        .reminders
        .iter()
        .filter(|(_, reminder)| reminder.is_pending_for(user) && reminder.at <= now)
        .min_by_key(|(id, reminder)| (reminder.at, *id))
        .map(|(&id, reminder)| (id, reminder))
}

pub fn local_time(timestamp: i64) -> Option<DateTime<Local>> {
    DateTime::from_timestamp(timestamp, 0)
        .filter(|time| (0..=10_000).contains(&time.year()))
        .map(|time| time.with_timezone(&Local))
}

fn month_start(date: NaiveDate) -> NaiveDate {
    date.with_day(1).unwrap()
}
