use std::collections::{BTreeMap, BTreeSet};

use chrono::{DateTime, NaiveDate};
use serde::{Deserialize, Serialize};

pub type Result<T> = std::result::Result<T, String>;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize, Serialize)]
pub enum Role {
    Lead,
    Assistant,
    Developer,
}

impl Role {
    pub fn label(self) -> &'static str {
        match self {
            Self::Lead => "Тимлид",
            Self::Assistant => "Помощник тимлида",
            Self::Developer => "Разработчик",
        }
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
            return Err(format!(
                "users.txt, строка {}. Ожидаются логин, имя и должность.",
                index + 1
            ));
        }
        let role = match fields[2].to_lowercase().as_str() {
            "тимлид" => Role::Lead,
            "помощник тимлида" => Role::Assistant,
            "разработчик" => Role::Developer,
            _ => {
                return Err(format!(
                    "users.txt, строка {}. Неизвестная должность.",
                    index + 1
                ));
            }
        };
        let login = normalize_login(fields[0]);
        let user = User {
            id: login.clone(),
            name: fields[1].into(),
            role,
        };
        if users.insert(login, user).is_some() {
            return Err(format!(
                "users.txt, строка {}. Логин повторяется.",
                index + 1
            ));
        }
    }
    if !users.values().any(|user| user.role == Role::Lead) {
        return Err("В users.txt должна быть хотя бы одна учётная запись тимлида.".into());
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

    pub fn label(self) -> &'static str {
        match self {
            Self::Idea => "Идеи",
            Self::Assigned => "Назначена",
            Self::Doing => "Взято в работу",
            Self::Review => "На проверке",
            Self::Done => "Задача завершена",
        }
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
    pub fn can_move(&self, user: &User, to: Status) -> bool {
        let adjacent = self.status.neighbor(-1) == Some(to) || self.status.neighbor(1) == Some(to);
        adjacent
            && to != Status::Idea
            && self.assignee.is_some()
            && (user.role != Role::Developer
                || (self.assignee.as_deref() == Some(&user.id)
                    && self.status != Status::Done
                    && to != Status::Done))
    }

    pub fn can_assign(&self, actor: &User, target: &User, users: &BTreeMap<String, User>) -> bool {
        self.status != Status::Done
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
    pub tasks: BTreeMap<u64, Task>,
    pub reminders: BTreeMap<u64, Reminder>,
}

fn required(value: &str, max: usize, field: &str) -> Result<()> {
    if value.trim().is_empty() || value.chars().count() > max {
        return Err(format!(
            "Поле «{field}» должно содержать от 1 до {max} символов."
        ));
    }
    Ok(())
}

fn validate_reminder(text: &str, at: i64) -> Result<()> {
    required(text, 160, "Текст напоминания")?;
    if DateTime::from_timestamp(at, 0).is_none() {
        return Err("Укажите корректную дату и время напоминания.".into());
    }
    Ok(())
}

impl Board {
    fn task(&self, id: u64) -> Result<&Task> {
        self.tasks
            .get(&id)
            .ok_or_else(|| "Задача отсутствует на доске.".into())
    }

    pub fn validate(
        &self,
        users: &BTreeMap<String, User>,
        actor: &User,
        action: &Action,
    ) -> Result<()> {
        let person = |login: &str| {
            users
                .get(login)
                .ok_or_else(|| "Исполнитель отсутствует в списке пользователей.".to_string())
        };
        let check_revision = |task: &Task, revision| -> Result<()> {
            if task.revision == revision {
                Ok(())
            } else {
                Err("Данные задачи уже изменились. Проверьте карточку и повторите действие.".into())
            }
        };
        match action {
            Action::Create {
                title,
                description,
                assignee,
                ..
            } => {
                if actor.role != Role::Lead {
                    return Err("Создавать задачи может только тимлид.".into());
                }
                required(title, 140, "Название")?;
                if description.chars().count() > 6000 {
                    return Err("В описании допустимо до 6000 символов.".into());
                }
                if let Some(login) = assignee {
                    person(login)?;
                }
            }
            Action::SetDeadline { task, revision, .. } => {
                if actor.role != Role::Lead {
                    return Err("Менять сроки задач может только тимлид.".into());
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
                    return Err("У вас нет прав назначить этого исполнителя.".into());
                }
            }
            Action::Move { task, revision, to } => {
                let task = self.task(*task)?;
                check_revision(task, *revision)?;
                if !task.can_move(actor, *to) {
                    return Err(
                        "Этот переход недоступен для вашей роли или текущего статуса.".into(),
                    );
                }
            }
            Action::Comment { task, text } => {
                self.task(*task)?;
                required(text, 4000, "Комментарий")?;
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
                    return Err("Разработчик может создавать напоминания только для себя.".into());
                }
                if let ReminderRecipient::User(id) = recipient {
                    users
                        .get(id)
                        .ok_or("Получатель отсутствует в списке пользователей.")?;
                }
                validate_reminder(text, *at)?;
            }
            Action::AcknowledgeReminder { id } => {
                if !self
                    .reminders
                    .get(id)
                    .is_some_and(|reminder| reminder.is_visible_to(&actor.id))
                {
                    return Err("Напоминание недоступно или уже удалено.".into());
                }
            }
            Action::RemoveReminder { id } => {
                if !self
                    .reminders
                    .get(id)
                    .is_some_and(|reminder| reminder.can_remove(&actor.id))
                {
                    return Err(
                        "У вас нет прав удалить это напоминание или оно уже удалено.".into(),
                    );
                }
            }
        }
        Ok(())
    }

    pub fn apply(&mut self, event: Event) -> Result<()> {
        if event.format != 2 || event.number != self.revision + 1 {
            return Err("Неверная версия или последовательность журнала.".into());
        }
        match event.action {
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
                let task = self
                    .tasks
                    .get_mut(&task)
                    .ok_or("Журнал ссылается на неизвестную задачу.")?;
                task.deadline = deadline;
                task.revision = event.number;
            }
            Action::Assign { task, assignee, .. } => {
                let task = self
                    .tasks
                    .get_mut(&task)
                    .ok_or("Журнал ссылается на неизвестную задачу.")?;
                task.assignee = Some(assignee);
                if task.status == Status::Idea {
                    task.status = Status::Assigned;
                }
                task.revision = event.number;
            }
            Action::Move { task, to, .. } => {
                let task = self
                    .tasks
                    .get_mut(&task)
                    .ok_or("Журнал ссылается на неизвестную задачу.")?;
                task.status = to;
                task.revision = event.number;
            }
            Action::Comment { task, text } => {
                let task = self
                    .tasks
                    .get_mut(&task)
                    .ok_or("Журнал ссылается на неизвестную задачу.")?;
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
