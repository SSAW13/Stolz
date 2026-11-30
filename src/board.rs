use std::collections::BTreeMap;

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
    pub revision: u64,
    pub comments: Vec<Comment>,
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
}

fn required(value: &str, max: usize, field: &str) -> Result<()> {
    if value.trim().is_empty() || value.chars().count() > max {
        return Err(format!(
            "Поле «{field}» должно содержать от 1 до {max} символов."
        ));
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
                Err("Статус или исполнитель уже изменились. Проверьте карточку и повторите действие.".into())
            }
        };
        match action {
            Action::Create {
                title,
                description,
                assignee,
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
                        comments: Vec::new(),
                        revision: event.number,
                    },
                );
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
        }
        self.revision = event.number;
        Ok(())
    }
}
