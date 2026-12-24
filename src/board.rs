use std::collections::{BTreeMap, BTreeSet};

use chrono::{DateTime, NaiveDate};
use serde::{Deserialize, Serialize};

use crate::i18n::{AppError, Language, Text};

pub type Result<T> = std::result::Result<T, AppError>;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize, Serialize)]
pub enum Role {
    Lead,
    Assistant,
    Developer,
}

impl Role {
    pub fn label(self, language: Language) -> &'static str {
        match self {
            Self::Lead => Text::Lead,
            Self::Assistant => Text::Assistant,
            Self::Developer => Text::Developer,
        }
        .get(language)
    }
}

#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct User {
    pub id: String,
    pub name: String,
    pub role: Role,
}

impl User {
    pub fn can_choose_reminder_recipient(&self) -> bool {
        matches!(self.role, Role::Lead | Role::Assistant)
    }
}

pub fn parse_users(text: &str) -> Result<BTreeMap<String, User>> {
    let mut users = BTreeMap::new();
    for (index, line) in text.trim_start_matches('\u{feff}').lines().enumerate() {
        let line = line.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }

        let fields: Vec<_> = line.split('|').map(str::trim).collect();
        if fields.len() != 3 || fields[0].is_empty() || fields[1].is_empty() {
            return Err(Text::LegacyFields.with(&[&(index + 1)]));
        }
        let role = match fields[2].to_lowercase().as_str() {
            "тимлид" => Role::Lead,
            "помощник тимлида" => Role::Assistant,
            "разработчик" => Role::Developer,
            _ => {
                return Err(Text::LegacyRole.with(&[&(index + 1)]));
            }
        };
        let login = normalize_login(fields[0]);
        let user = User {
            id: login.clone(),
            name: fields[1].into(),
            role,
        };
        if users.insert(login, user).is_some() {
            return Err(Text::LegacyDuplicate.with(&[&(index + 1)]));
        }
    }
    if !users.values().any(|user| user.role == Role::Lead) {
        return Err(Text::LegacyLead.into());
    }
    Ok(users)
}

pub fn normalize_login(login: &str) -> String {
    if cfg!(windows) {
        login.trim().to_lowercase()
    } else {
        login.trim().into()
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Status {
    Idea,
    Assigned,
    Doing,
    Review,
    Done,
}

impl Status {
    pub const ALL: [Self; 5] = [
        Self::Idea,
        Self::Assigned,
        Self::Doing,
        Self::Review,
        Self::Done,
    ];

    pub fn label(self, language: Language) -> &'static str {
        match self {
            Self::Idea => Text::Idea,
            Self::Assigned => Text::Assigned,
            Self::Doing => Text::Doing,
            Self::Review => Text::Review,
            Self::Done => Text::DoneStatus,
        }
        .get(language)
    }

    pub fn neighbor(self, delta: isize) -> Option<Self> {
        let index = Self::ALL.iter().position(|&status| status == self)?;
        Self::ALL.get(index.checked_add_signed(delta)?).copied()
    }
}

#[derive(Clone, Debug)]
pub struct Comment {
    pub author: String,
    pub time: i64,
    pub text: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CheckItem {
    pub id: u64,
    pub text: String,
    pub done: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct HistoryEntry {
    pub author: String,
    pub time: i64,
    pub change: Change,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Change {
    Created {
        assignee: Option<String>,
        deadline: Option<NaiveDate>,
    },
    Assigned(String),
    Moved(Status),
    Deadline(Option<NaiveDate>),
    Commented,
    Archived,
    Restored,
    Blocked(Option<String>),
    Added(String),
    Checked(String, bool),
    Removed(String),
}

#[derive(Clone, Debug)]
pub struct Task {
    pub id: u64,
    pub title: String,
    pub description: String,
    pub author: String,
    pub time: i64,
    pub status: Status,
    pub assignee: Option<String>,
    pub deadline: Option<NaiveDate>,
    pub revision: u64,
    pub comments: Vec<Comment>,
    pub blocked: Option<String>,
    pub checklist: Vec<CheckItem>,
    pub history: Vec<HistoryEntry>,
}

#[derive(Clone, Debug)]
pub struct Reminder {
    pub owner: Option<String>,
    creator: String,
    pub text: String,
    pub at: i64,
    acknowledged_by: BTreeSet<String>,
}

impl Reminder {
    pub fn is_visible_to(&self, user: &str) -> bool {
        self.owner.as_deref().is_none_or(|owner| owner == user)
    }

    pub fn is_pending_for(&self, user: &str) -> bool {
        self.is_visible_to(user) && !self.acknowledged_by.contains(user)
    }

    pub fn can_remove(&self, user: &str) -> bool {
        self.owner.as_deref().unwrap_or(&self.creator) == user
    }
}

#[derive(Clone, Debug, Deserialize, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum ReminderRecipient {
    Everyone,
    User(String),
}

impl Task {
    pub fn can_edit_progress(&self, actor: &User) -> bool {
        self.status != Status::Done
            && (matches!(actor.role, Role::Lead | Role::Assistant)
                || self.assignee.as_ref() == Some(&actor.id))
    }

    pub fn can_manage(&self, actor: &User) -> bool {
        matches!(actor.role, Role::Lead | Role::Assistant)
            && matches!(self.status, Status::Idea | Status::Done)
    }

    pub fn can_move(&self, user: &User, to: Status) -> bool {
        let adjacent = self.status.neighbor(-1) == Some(to) || self.status.neighbor(1) == Some(to);
        adjacent
            && self.blocked.is_none()
            && to != Status::Idea
            && self.assignee.is_some()
            && (user.role != Role::Developer
                || (self.assignee.as_deref() == Some(&user.id)
                    && self.status != Status::Done
                    && to != Status::Done))
    }

    pub fn can_assign(&self, actor: &User, target: &User, users: &BTreeMap<String, User>) -> bool {
        self.status != Status::Done
            && (self.status != Status::Idea || self.blocked.is_none())
            && self.assignee.as_ref() != Some(&target.id)
            && match actor.role {
                Role::Lead => true,
                Role::Assistant => {
                    target.role == Role::Developer
                        && self.assignee.as_ref().is_none_or(|current| {
                            users
                                .get(current)
                                .is_some_and(|user| user.role == Role::Developer)
                        })
                }
                Role::Developer => false,
            }
    }
}

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(tag = "action", rename_all = "snake_case")]
pub enum Action {
    SetBlock {
        task: u64,
        revision: u64,
        reason: Option<String>,
    },
    AddCheck {
        task: u64,
        revision: u64,
        text: String,
    },
    SetCheck {
        task: u64,
        revision: u64,
        item: u64,
        done: bool,
    },
    RemoveCheck {
        task: u64,
        revision: u64,
        item: u64,
    },
    Archive {
        task: u64,
        revision: u64,
    },
    Restore {
        task: u64,
        revision: u64,
    },
    Delete {
        task: u64,
        revision: u64,
    },
    Create {
        title: String,
        description: String,
        assignee: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        deadline: Option<NaiveDate>,
    },
    SetDeadline {
        task: u64,
        revision: u64,
        deadline: Option<NaiveDate>,
    },
    Assign {
        task: u64,
        revision: u64,
        assignee: String,
    },
    Move {
        task: u64,
        revision: u64,
        to: Status,
    },
    Comment {
        task: u64,
        text: String,
    },
    AddReminder {
        text: String,
        at: i64,
    },
    ScheduleReminder {
        text: String,
        at: i64,
        recipient: ReminderRecipient,
    },
    AcknowledgeReminder {
        id: u64,
    },
    RemoveReminder {
        id: u64,
    },
}

#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct Event {
    pub format: u8,
    pub number: u64,
    pub request: uuid::Uuid,
    pub actor: String,
    pub author: String,
    pub time: i64,
    pub action: Action,
}

#[derive(Clone, Debug, Default)]
pub struct Board {
    pub revision: u64,
    pub archive: BTreeMap<u64, Task>,
    pub tasks: BTreeMap<u64, Task>,
    pub reminders: BTreeMap<u64, Reminder>,
}

fn required(value: &str, max: usize, message: Text) -> Result<()> {
    if value.trim().is_empty() || value.chars().count() > max {
        return Err(message.with(&[&max]));
    }
    Ok(())
}

fn validate_reminder(text: &str, at: i64) -> Result<()> {
    required(text, 160, Text::ReminderLength)?;
    if DateTime::from_timestamp(at, 0).is_none() {
        return Err(Text::InvalidReminderDate.into());
    }
    Ok(())
}

impl Board {
    fn task(&self, id: u64) -> Result<&Task> {
        self.tasks.get(&id).ok_or_else(|| Text::TaskMissing.into())
    }

    pub fn validate(
        &self,
        users: &BTreeMap<String, User>,
        actor: &User,
        action: &Action,
    ) -> Result<()> {
        let person = |login: &str| users.get(login).ok_or(Text::AssigneeMissing);
        let check_revision = |task: &Task, revision| -> Result<()> {
            if task.revision == revision {
                Ok(())
            } else {
                Err(Text::TaskChanged.into())
            }
        };
        let progress_task = |id, revision| -> Result<&Task> {
            let card = self.task(id)?;
            check_revision(card, revision)?;
            if !card.can_edit_progress(actor) {
                return Err(Text::ProgressDenied.into());
            }
            Ok(card)
        };
        match action {
            Action::SetBlock {
                task,
                revision,
                reason,
            } => {
                let card = progress_task(*task, *revision)?;
                if let Some(reason) = reason {
                    required(reason, 300, Text::BlockLength)?;
                }
                if card.blocked.as_deref() == reason.as_deref().map(str::trim) {
                    return Err(Text::TaskChanged.into());
                }
            }
            Action::AddCheck {
                task,
                revision,
                text,
            } => {
                progress_task(*task, *revision)?;
                required(text, 200, Text::CheckLength)?;
            }
            Action::SetCheck {
                task,
                revision,
                item,
                ..
            }
            | Action::RemoveCheck {
                task,
                revision,
                item,
            } => {
                let card = progress_task(*task, *revision)?;
                let current = card
                    .checklist
                    .iter()
                    .find(|row| row.id == *item)
                    .ok_or(Text::TaskChanged)?;
                if matches!(action, Action::SetCheck { done, .. } if current.done == *done) {
                    return Err(Text::TaskChanged.into());
                }
            }
            Action::Archive { task, revision }
            | Action::Delete { task, revision }
            | Action::Restore { task, revision } => {
                let source = if matches!(action, Action::Restore { .. }) {
                    &self.archive
                } else {
                    &self.tasks
                };
                let card = source.get(task).ok_or(Text::TaskChanged)?;
                check_revision(card, *revision)?;
                if !card.can_manage(actor) {
                    return Err(Text::ManageDenied.into());
                }
            }
            Action::Create {
                title,
                description,
                assignee,
                ..
            } => {
                if actor.role != Role::Lead {
                    return Err(Text::OnlyLeadCreates.into());
                }
                required(title, 140, Text::TitleLength)?;
                if description.chars().count() > 6000 {
                    return Err(Text::DescriptionLength.into());
                }
                if let Some(login) = assignee {
                    person(login)?;
                }
            }
            Action::SetDeadline { task, revision, .. } => {
                if actor.role != Role::Lead {
                    return Err(Text::OnlyLeadEditsDeadline.into());
                }
                check_revision(self.task(*task)?, *revision)?;
            }
            Action::Assign {
                task,
                revision,
                assignee,
            } => {
                let task = self.task(*task)?;
                check_revision(task, *revision)?;
                let target = person(assignee)?;
                if !task.can_assign(actor, target, users) {
                    return Err(Text::AssignmentDenied.into());
                }
            }
            Action::Move { task, revision, to } => {
                let task = self.task(*task)?;
                check_revision(task, *revision)?;
                if !task.can_move(actor, *to) {
                    return Err(Text::TransitionDenied.into());
                }
            }
            Action::Comment { task, text } => {
                self.task(*task)?;
                required(text, 4000, Text::CommentLength)?;
            }
            Action::AddReminder { text, at } => {
                validate_reminder(text, *at)?;
            }
            Action::ScheduleReminder {
                text,
                at,
                recipient,
            } => {
                if !actor.can_choose_reminder_recipient() {
                    return Err(Text::DeveloperReminder.into());
                }
                if let ReminderRecipient::User(id) = recipient {
                    users.get(id).ok_or(Text::RecipientMissing)?;
                }
                validate_reminder(text, *at)?;
            }
            Action::AcknowledgeReminder { id } => {
                if !self
                    .reminders
                    .get(id)
                    .is_some_and(|reminder| reminder.is_visible_to(&actor.id))
                {
                    return Err(Text::ReminderMissing.into());
                }
            }
            Action::RemoveReminder { id } => {
                if !self
                    .reminders
                    .get(id)
                    .is_some_and(|reminder| reminder.can_remove(&actor.id))
                {
                    return Err(Text::ReminderDeletionDenied.into());
                }
            }
        }
        Ok(())
    }

    pub fn apply(&mut self, event: Event) -> Result<()> {
        if event.format != 2 || event.number != self.revision + 1 {
            return Err(Text::JournalOrder.into());
        }
        // Derive the timeline while replaying the journal, including pre-1.2 events.
        let entry = |change| HistoryEntry {
            author: event.author.clone(),
            time: event.time,
            change,
        };
        match event.action {
            Action::SetBlock { task, reason, .. } => {
                let card = self.tasks.get_mut(&task).ok_or(Text::UnknownJournalTask)?;
                card.blocked = reason.map(|text| text.trim().to_owned());
                card.history
                    .push(entry(Change::Blocked(card.blocked.clone())));
                card.revision = event.number;
            }
            Action::AddCheck { task, text, .. } => {
                let card = self.tasks.get_mut(&task).ok_or(Text::UnknownJournalTask)?;
                let text = text.trim().to_owned();
                card.history.push(entry(Change::Added(text.clone())));
                card.checklist.push(CheckItem {
                    id: event.number,
                    text,
                    done: false,
                });
                card.revision = event.number;
            }
            Action::SetCheck {
                task, item, done, ..
            } => {
                let card = self.tasks.get_mut(&task).ok_or(Text::UnknownJournalTask)?;
                let row = card
                    .checklist
                    .iter_mut()
                    .find(|row| row.id == item)
                    .ok_or(Text::TaskChanged)?;
                row.done = done;
                card.history
                    .push(entry(Change::Checked(row.text.clone(), done)));
                card.revision = event.number;
            }
            Action::RemoveCheck { task, item, .. } => {
                let card = self.tasks.get_mut(&task).ok_or(Text::UnknownJournalTask)?;
                let index = card
                    .checklist
                    .iter()
                    .position(|row| row.id == item)
                    .ok_or(Text::TaskChanged)?;
                let row = card.checklist.remove(index);
                card.history.push(entry(Change::Removed(row.text)));
                card.revision = event.number;
            }
            Action::Archive { task, .. } | Action::Restore { task, .. } => {
                let (from, to, change) = if matches!(event.action, Action::Archive { .. }) {
                    (&mut self.tasks, &mut self.archive, Change::Archived)
                } else {
                    (&mut self.archive, &mut self.tasks, Change::Restored)
                };
                let mut card = from.remove(&task).ok_or(Text::UnknownJournalTask)?;
                card.revision = event.number;
                card.history.push(entry(change));
                to.insert(task, card);
            }
            Action::Delete { task, .. } => {
                self.tasks.remove(&task).ok_or(Text::UnknownJournalTask)?;
            }
            Action::Create {
                title,
                description,
                assignee,
                deadline,
            } => {
                let status = if assignee.is_some() {
                    Status::Assigned
                } else {
                    Status::Idea
                };
                self.tasks.insert(
                    event.number,
                    Task {
                        history: vec![entry(Change::Created {
                            assignee: assignee.clone(),
                            deadline,
                        })],
                        blocked: None,
                        checklist: Vec::new(),
                        id: event.number,
                        title,
                        description,
                        author: event.author,
                        time: event.time,
                        status,
                        assignee,
                        deadline,
                        comments: Vec::new(),
                        revision: event.number,
                    },
                );
            }
            Action::SetDeadline { task, deadline, .. } => {
                let task = self.tasks.get_mut(&task).ok_or(Text::UnknownJournalTask)?;
                task.history.push(entry(Change::Deadline(deadline)));
                task.deadline = deadline;
                task.revision = event.number;
            }
            Action::Assign { task, assignee, .. } => {
                let task = self.tasks.get_mut(&task).ok_or(Text::UnknownJournalTask)?;
                task.history.push(entry(Change::Assigned(assignee.clone())));
                task.assignee = Some(assignee);
                if task.status == Status::Idea {
                    task.status = Status::Assigned;
                }
                task.revision = event.number;
            }
            Action::Move { task, to, .. } => {
                let task = self.tasks.get_mut(&task).ok_or(Text::UnknownJournalTask)?;
                task.history.push(entry(Change::Moved(to)));
                task.status = to;
                task.revision = event.number;
            }
            Action::Comment { task, text } => {
                let task = self.tasks.get_mut(&task).ok_or(Text::UnknownJournalTask)?;
                task.history.push(entry(Change::Commented));
                task.comments.push(Comment {
                    author: event.author,
                    time: event.time,
                    text,
                });
            }
            Action::AddReminder { text, at } => {
                self.reminders.insert(
                    event.number,
                    Reminder {
                        owner: Some(event.actor.clone()),
                        creator: event.actor,
                        text,
                        at,
                        acknowledged_by: BTreeSet::new(),
                    },
                );
            }
            Action::ScheduleReminder {
                text,
                at,
                recipient,
            } => {
                let owner = match recipient {
                    ReminderRecipient::Everyone => None,
                    ReminderRecipient::User(id) => Some(id),
                };
                self.reminders.insert(
                    event.number,
                    Reminder {
                        owner,
                        creator: event.actor,
                        text,
                        at,
                        acknowledged_by: BTreeSet::new(),
                    },
                );
            }
            Action::AcknowledgeReminder { id } => {
                if let Some(reminder) = self.reminders.get_mut(&id) {
                    reminder.acknowledged_by.insert(event.actor);
                }
            }
            Action::RemoveReminder { id } => {
                self.reminders.remove(&id);
            }
        }
        self.revision = event.number;
        Ok(())
    }
}
