use std::{fs, path::PathBuf, process::Command, sync::Arc, thread, time::Duration};

use uuid::Uuid;
use zeroize::Zeroizing;

use crate::{
    accounts::{EditAccount, HEADER, legacy_id},
    board::{Action, Board, Change, Event, Role, Status},
    storage::{Startup, Store},
};

const USERS: &str = "\u{feff}# Пользователи\nlead | Алексей | тимлид\naide | Мария | помощник тимлида\ndev1 | Иван | разработчик\ndev2 | Ольга | разработчик\n";

struct Fixture(PathBuf);

impl Fixture {
    fn empty() -> Self {
        let root = std::env::temp_dir().join(format!("kanban-test-{}", Uuid::new_v4()));
        fs::create_dir(&root).unwrap();
        Self(root)
    }

    fn new() -> Self {
        let fixture = Self::empty();
        fs::write(fixture.0.join("users.txt"), USERS).unwrap();
        let lead = Store::setup(
            fixture.0.clone(),
            Startup::Legacy,
            "Алексей".into(),
            &secret("lead"),
            false,
        )
        .unwrap();
        for (alias, name, role) in [
            ("aide", "Мария", Role::Assistant),
            ("dev1", "Иван", Role::Developer),
            ("dev2", "Ольга", Role::Developer),
        ] {
            let revision = lead.accounts().unwrap().revision;
            lead.edit_account(
                revision,
                EditAccount::Save {
                    id: Some(legacy_id(alias)),
                    name: name.into(),
                    role,
                    login: secret(alias),
                },
            )
            .unwrap();
        }
        fixture
    }

    fn store(&self, login: &str) -> Store {
        Store::sign_in(self.0.clone(), &secret(login)).unwrap()
    }
}

impl Drop for Fixture {
    fn drop(&mut self) {
        fs::remove_dir_all(&self.0).ok();
    }
}

fn secret(alias: &str) -> Zeroizing<String> {
    Zeroizing::new(format!("{alias}--sample-access"))
}

fn create(assignee: Option<&str>) -> Action {
    Action::Create {
        title: "Проверить работу доски".into(),
        description: "Текст исходной задачи".into(),
        assignee: assignee.map(legacy_id),
        deadline: None,
    }
}

fn save(store: &Store, board: &mut Board, action: Action) {
    store.commit(board, Uuid::new_v4(), action).unwrap();
}

fn reject(store: &Store, board: &mut Board, action: Action) -> String {
    store
        .commit(board, Uuid::new_v4(), action)
        .unwrap_err()
        .to_string()
}

fn assign(revision: u64, assignee: &str) -> Action {
    Action::Assign {
        task: 1,
        revision,
        assignee: legacy_id(assignee),
    }
}

fn move_to(revision: u64, to: Status) -> Action {
    Action::Move {
        task: 1,
        revision,
        to,
    }
}

#[test]
fn roles_and_statuses_are_enforced_on_write() {
    let f = Fixture::new();
    let lead = f.store("lead");
    let aide = f.store("aide");
    let dev1 = f.store("dev1");
    let dev2 = f.store("dev2");
    let mut board = Board::default();
    assert!(Store::sign_in(f.0.clone(), &secret("stranger")).is_err());
    reject(&aide, &mut board, create(None));
    reject(&dev1, &mut board, create(Some("dev1")));
    save(&lead, &mut board, create(None));
    assert_eq!(board.tasks[&1].status, Status::Idea);
    reject(&dev1, &mut board, assign(1, "dev1"));
    reject(&aide, &mut board, assign(1, "lead"));

    save(&lead, &mut board, assign(1, "aide"));
    reject(&aide, &mut board, assign(2, "dev1"));
    save(&lead, &mut board, assign(2, "dev1"));
    save(&aide, &mut board, assign(3, "dev2"));
    assert_eq!(board.tasks[&1].status, Status::Assigned);
    reject(&dev1, &mut board, move_to(4, Status::Doing));
    reject(&dev2, &mut board, move_to(4, Status::Review));
    save(&dev2, &mut board, move_to(4, Status::Doing));

    for store in [&lead, &aide, &dev1, &dev2] {
        save(
            store,
            &mut board,
            Action::Comment {
                task: 1,
                text: "Комментарий".into(),
            },
        );
    }
    save(&dev2, &mut board, move_to(5, Status::Review));
    reject(&dev2, &mut board, move_to(10, Status::Done));
    save(&aide, &mut board, move_to(10, Status::Done));

    let mut reopened = Arc::new(Board::default());
    assert!(lead.snapshot(&mut reopened).unwrap().1.is_none());
    let task = &reopened.tasks[&1];
    assert_eq!(task.comments.len(), 4);
    assert_eq!(task.description, "Текст исходной задачи");
    assert_eq!(task.status, Status::Done);
}

#[test]
fn stale_moves_are_rejected_and_latest_role_is_loaded() {
    let f = Fixture::new();
    let lead = f.store("lead");
    let dev = f.store("dev1");
    let mut first = Board::default();
    let mut second = Board::default();
    save(&lead, &mut first, create(Some("dev1")));
    save(&dev, &mut second, move_to(1, Status::Doing));
    assert!(reject(&lead, &mut first, assign(1, "dev2")).contains("уже изменились"));
    assert_eq!(first.tasks[&1].status, Status::Doing);
    lead.edit_account(
        lead.accounts().unwrap().revision,
        EditAccount::Remove(legacy_id("dev1")),
    )
    .unwrap();
    assert!(reject(&dev, &mut second, move_to(2, Status::Review)).contains("Доступ изменился"));
}

#[test]
fn abandoned_file_does_not_affect_replay() {
    let f = Fixture::new();
    let lead = f.store("lead");
    let mut board = Board::default();
    save(&lead, &mut board, create(None));
    fs::write(f.0.join("board-data/.abandoned.tmp"), "{").unwrap();
    save(&lead, &mut board, create(None));
    let mut reopened = Arc::new(Board::default());
    assert!(lead.snapshot(&mut reopened).unwrap().1.is_none());
    assert_eq!(reopened.tasks.len(), 2);
}

#[test]
fn simultaneous_processes_keep_all_comments() {
    let f = Fixture::new();
    let lead = f.store("lead");
    let mut board = Board::default();
    save(&lead, &mut board, create(None));
    let binary = std::env::current_exe().unwrap();
    let mut children: Vec<_> = ["lead", "aide", "dev1", "dev2"]
        .into_iter()
        .map(|login| {
            Command::new(&binary)
                .args(["--exact", "tests::comment_worker", "--ignored"])
                .env("KANBAN_TEST_DIR", &f.0)
                .env("KANBAN_TEST_ACCOUNT", login)
                .spawn()
                .unwrap()
        })
        .collect();
    thread::sleep(Duration::from_millis(100));
    fs::write(f.0.join("go"), []).unwrap();
    for child in &mut children {
        assert!(child.wait().unwrap().success());
    }
    let mut reopened = Arc::new(Board::default());
    assert!(lead.snapshot(&mut reopened).unwrap().1.is_none());
    assert_eq!(reopened.revision, 65);
    let task = &reopened.tasks[&1];
    assert_eq!(task.comments.len(), 64);
    for author in ["Алексей", "Мария", "Иван", "Ольга"] {
        assert_eq!(
            task.comments
                .iter()
                .filter(|comment| comment.author == author)
                .count(),
            16
        );
    }
}

#[test]
#[ignore = "Запускается четырьмя процессами в тесте одновременной записи"]
fn comment_worker() {
    let Some(root) = std::env::var_os("KANBAN_TEST_DIR").map(PathBuf::from) else {
        return;
    };
    let alias = std::env::var("KANBAN_TEST_ACCOUNT").unwrap();
    let store = Store::sign_in(root.clone(), &secret(&alias)).unwrap();
    for _ in 0..100 {
        if root.join("go").exists() {
            let mut board = Board::default();
            for index in 0..16 {
                save(
                    &store,
                    &mut board,
                    Action::Comment {
                        task: 1,
                        text: format!("Комментарий {index}"),
                    },
                );
            }
            return;
        }
        thread::sleep(Duration::from_millis(20));
    }
    panic!("Не получен сигнал запуска");
}

#[test]
fn typed_login_controls_session_and_permissions() {
    use crate::worker::{self, Command as SessionCommand};

    let f = Fixture::new();
    let (commands, updates) = worker::start(eframe::egui::Context::default(), Ok(f.0.clone()));
    let receive = || updates.recv_timeout(Duration::from_secs(10)).unwrap();
    assert!(receive().account.is_none());

    commands
        .send(SessionCommand::SignIn(secret("unknown")))
        .unwrap();
    let refused = receive();
    assert!(refused.account.is_none());
    assert!(refused.users.unwrap_err().to_string().contains("Неверный"));

    commands
        .send(SessionCommand::SignIn(secret("lead")))
        .unwrap();
    let signed_in = receive();
    assert_eq!(
        signed_in.account.as_deref(),
        Some(legacy_id("lead").as_str())
    );
    assert_eq!(
        signed_in.users.unwrap()[&legacy_id("lead")].role,
        crate::board::Role::Lead
    );

    commands
        .send(SessionCommand::Save(create(Some("dev1"))))
        .unwrap();
    assert!(receive().saved.unwrap().is_ok());

    commands.send(SessionCommand::SignOut).unwrap();
    let signed_out = receive();
    assert!(signed_out.account.is_none());
    assert!(signed_out.board.tasks.is_empty());

    commands
        .send(SessionCommand::SignIn(Zeroizing::new(format!(
            " {} ",
            secret("dev1").as_str()
        ))))
        .unwrap();
    let developer = receive();
    assert_eq!(
        developer.account.as_deref(),
        Some(legacy_id("dev1").as_str())
    );
    assert_eq!(
        developer.users.unwrap()[&legacy_id("dev1")].role,
        crate::board::Role::Developer
    );
    assert_eq!(developer.board.tasks.len(), 1);
    commands.send(SessionCommand::Save(create(None))).unwrap();
    assert!(receive().saved.unwrap().is_err());
}

#[test]
fn setup_only_discards_a_journal_when_users_are_missing_and_reset_is_confirmed() {
    let fixture = Fixture::empty();
    let root = &fixture.0;
    let journal = root.join("board-data");
    let users = root.join("users.txt");
    fs::create_dir(&journal).unwrap();
    fs::write(journal.join("test-data"), "old tasks").unwrap();

    let startup = Startup::New { reset: true };
    assert_eq!(Store::startup(root).unwrap(), startup);
    assert!(
        Store::setup(
            root.clone(),
            startup,
            "Тимлид".into(),
            &secret("lead"),
            false
        )
        .is_err()
    );
    assert!(journal.join("test-data").exists());
    assert!(!users.exists());

    fs::write(&users, [0xff]).unwrap();
    assert!(Store::startup(root).is_err());
    assert!(
        Store::setup(
            root.clone(),
            startup,
            "Тимлид".into(),
            &secret("lead"),
            true
        )
        .is_err()
    );
    assert!(journal.join("test-data").exists());
    fs::remove_file(&users).unwrap();

    let lead = Store::setup(
        root.clone(),
        startup,
        "Тимлид".into(),
        &secret("lead"),
        true,
    )
    .unwrap();
    assert_eq!(Store::startup(root).unwrap(), Startup::Ready);
    assert!(!journal.exists());
    assert!(!root.join("board-data.reset").exists());
    let mut board = Board::default();
    save(&lead, &mut board, create(None));
    assert_eq!(board.revision, 1);
    assert!(
        Store::setup(
            root.clone(),
            startup,
            "Другой".into(),
            &secret("second"),
            true
        )
        .is_err()
    );
    assert!(journal.join("00000000000000000001.json").exists());
}

#[test]
fn only_the_lead_can_edit_and_replaced_logins_lose_access() {
    let fixture = Fixture::new();
    let lead = fixture.store("lead");
    let dev = fixture.store("dev1");
    let current = lead.accounts().unwrap().revision;
    let edit = || EditAccount::Save {
        id: Some(legacy_id("dev1")),
        name: "Иван, новое имя".into(),
        role: Role::Developer,
        login: secret("rotated"),
    };
    assert!(dev.edit_account(current, edit()).is_err());
    assert!(
        lead.edit_account(current, EditAccount::Remove(legacy_id("lead")))
            .is_err()
    );
    lead.edit_account(current, edit()).unwrap();
    assert!(lead.edit_account(current, edit()).is_err());
    assert!(dev.accounts().is_err());
    assert!(Store::sign_in(fixture.0.clone(), &secret("dev1")).is_err());
    assert_eq!(fixture.store("rotated").account(), legacy_id("dev1"));

    let bytes = fs::read(fixture.0.join("users.txt")).unwrap();
    assert!(bytes.starts_with(HEADER));
    for text in [
        secret("lead").to_string(),
        secret("rotated").to_string(),
        "Иван, новое имя".into(),
    ] {
        assert!(
            !bytes
                .windows(text.len())
                .any(|span| span == text.as_bytes())
        );
    }
}

#[test]
fn migrating_a_plaintext_roster_preserves_old_tasks_and_assignments() {
    let fixture = Fixture::empty();
    let journal = fixture.0.join("board-data");
    fs::create_dir(&journal).unwrap();
    fs::write(fixture.0.join("users.txt"), USERS).unwrap();
    let old_event = Event {
        format: 1,
        number: 1,
        request: Uuid::new_v4(),
        actor: "lead".into(),
        author: "Алексей".into(),
        time: 0,
        action: Action::Create {
            title: "Старая карточка".into(),
            description: String::new(),
            assignee: Some("dev1".into()),
            deadline: None,
        },
    };
    let path = journal.join("00000000000000000001.json");
    fs::write(&path, serde_json::to_vec(&old_event).unwrap()).unwrap();

    let lead = Store::setup(
        fixture.0.clone(),
        Startup::Legacy,
        "Алексей".into(),
        &secret("lead"),
        false,
    )
    .unwrap();
    let accounts = lead.accounts().unwrap();
    assert_eq!(lead.account(), legacy_id("lead"));
    assert!(!accounts.roster[&legacy_id("dev1")].has_login());
    let mut board = Arc::new(Board::default());
    assert!(lead.snapshot(&mut board).unwrap().1.is_none());
    assert_eq!(board.tasks[&1].title, "Старая карточка");
    let history = &board.tasks[&1].history;
    assert_eq!(history.len(), 1);
    assert_eq!(
        history[0].change,
        Change::Created {
            assignee: Some(legacy_id("dev1")),
            deadline: None
        }
    );
    assert_eq!(history[0].author, "Алексей");
    assert_eq!(board.tasks[&1].deadline, None);
    assert_eq!(
        board.tasks[&1].assignee.as_deref(),
        Some(legacy_id("dev1").as_str())
    );
    assert!(path.exists());
}

#[test]
fn fresh_setup_and_user_creation_work_through_the_worker() {
    use crate::worker::{self, Command as SessionCommand};

    let fixture = Fixture::empty();
    let (commands, updates) =
        worker::start(eframe::egui::Context::default(), Ok(fixture.0.clone()));
    let receive = || updates.recv_timeout(Duration::from_secs(10)).unwrap();
    let startup = receive().startup.unwrap();
    assert_eq!(startup, Startup::New { reset: false });

    commands
        .send(SessionCommand::Setup {
            startup,
            name: "Первый тимлид".into(),
            secret: Zeroizing::new("т".into()),
            confirmed_reset: false,
        })
        .unwrap();
    let setup = receive();
    assert_eq!(setup.startup.unwrap(), Startup::Ready);
    let lead_id = setup.account.unwrap();
    assert_eq!(setup.users.unwrap()[&lead_id].role, Role::Lead);
    assert_eq!(
        Store::sign_in(fixture.0.clone(), "т").unwrap().account(),
        lead_id
    );

    commands
        .send(SessionCommand::EditAccount(
            setup.accounts_revision.unwrap(),
            EditAccount::Save {
                id: None,
                name: "Разработчик".into(),
                role: Role::Developer,
                login: Zeroizing::new("р".into()),
            },
        ))
        .unwrap();
    assert!(receive().account_saved.unwrap().is_ok());

    commands
        .send(SessionCommand::SignIn(Zeroizing::new("р".into())))
        .unwrap();
    let developer = receive();
    let developer_id = developer.account.unwrap();
    assert_ne!(developer_id, lead_id);
    assert_eq!(
        developer.users.unwrap()[&developer_id].role,
        Role::Developer
    );
}

#[test]
fn setup_recovers_a_reset_interrupted_before_or_after_writing_the_roster() {
    let fixture = Fixture::empty();
    let root = &fixture.0;
    let staged = root.join("board-data.reset");
    fs::create_dir(&staged).unwrap();
    fs::write(staged.join("test-data"), "old tasks").unwrap();
    let startup = Store::startup(root).unwrap();
    assert_eq!(startup, Startup::New { reset: true });
    Store::setup(
        root.clone(),
        startup,
        "Тимлид".into(),
        &secret("lead"),
        true,
    )
    .unwrap();
    assert!(!staged.exists());

    fs::create_dir(&staged).unwrap();
    fs::write(staged.join("test-data"), "old tasks").unwrap();
    assert!(Store::sign_in(root.clone(), &secret("stranger")).is_err());
    assert!(staged.exists());
    Store::sign_in(root.clone(), &secret("lead")).unwrap();
    assert!(!staged.exists());
}

#[test]
fn deadlines_survive_replay_and_only_leads_can_change_them() {
    use chrono::NaiveDate;

    let fixture = Fixture::new();
    let lead = fixture.store("lead");
    let developer = fixture.store("dev1");
    let today = NaiveDate::from_ymd_opt(2026, 11, 30).unwrap();
    let tomorrow = today.succ_opt().unwrap();
    let mut board = Board::default();
    save(&lead, &mut board, create(Some("lead")));
    save(
        &lead,
        &mut board,
        Action::Create {
            title: "Задача со сроком".into(),
            description: String::new(),
            assignee: Some(lead.account().into()),
            deadline: Some(tomorrow),
        },
    );
    let set_first = Action::SetDeadline {
        task: 1,
        revision: 1,
        deadline: Some(today),
    };
    assert!(reject(&developer, &mut board, set_first.clone()).contains("только тимлид"));
    save(&lead, &mut board, set_first);
    assert_eq!(
        crate::calendar::upcoming(&board, lead.account(), today)
            .iter()
            .filter_map(|event| match event.kind {
                crate::calendar::EventKind::Task(task) => Some(task.id),
                crate::calendar::EventKind::Reminder(..) => None,
            })
            .collect::<Vec<_>>(),
        [1, 2]
    );
    let remove_first = Action::SetDeadline {
        task: 1,
        revision: 1,
        deadline: None,
    };
    assert!(reject(&lead, &mut board, remove_first).contains("уже изменились"));
    save(
        &lead,
        &mut board,
        Action::SetDeadline {
            task: 1,
            revision: 3,
            deadline: None,
        },
    );

    let mut reopened = Arc::new(Board::default());
    let (accounts, error) = lead.snapshot(&mut reopened).unwrap();
    assert!(error.is_none());
    let users: std::collections::BTreeMap<_, _> = accounts
        .roster
        .into_iter()
        .map(|(id, entry)| (id, entry.user))
        .collect();
    assert_eq!(reopened.tasks[&1].deadline, None);
    assert_eq!(reopened.tasks[&2].deadline, Some(tomorrow));
    assert_eq!(
        crate::calendar::remaining(tomorrow, today, crate::i18n::Language::Russian),
        "завтра"
    );
    assert!(crate::calendar::parse_deadline("31.11.2026", crate::i18n::Language::Russian).is_err());

    use eframe::egui::{CentralPanel, Context, RawInput, Shape};
    let mut calendar = crate::calendar::Calendar::new(tomorrow);
    let frame = Context::default().run(RawInput::default(), |ctx| {
        CentralPanel::default().show(ctx, |ui| {
            calendar.show(ui, &reopened, &users[lead.account()], &users, today, true);
        });
    });
    assert!(frame.shapes.iter().any(|shape| {
        matches!(&shape.shape, Shape::Text(text) if text.galley.text().contains("Задача со сроком"))
    }));
}

#[test]
fn personal_reminders_persist_and_only_the_owner_can_acknowledge_or_delete() {
    use crate::calendar::next_due;

    let fixture = Fixture::new();
    let owner = fixture.store("dev1");
    let other = fixture.store("lead");
    let mut board = Board::default();
    let at = 1_800_000_000;
    save(
        &owner,
        &mut board,
        Action::AddReminder {
            text: "Проверить отчёт".into(),
            at,
        },
    );
    assert!(next_due(&board, owner.account(), at - 1).is_none());
    assert_eq!(next_due(&board, owner.account(), at).unwrap().0, 1);
    assert!(next_due(&board, other.account(), at).is_none());
    reject(&other, &mut board, Action::AcknowledgeReminder { id: 1 });
    reject(&other, &mut board, Action::RemoveReminder { id: 1 });
    save(&owner, &mut board, Action::AcknowledgeReminder { id: 1 });

    let mut reopened = Arc::new(Board::default());
    assert!(owner.snapshot(&mut reopened).unwrap().1.is_none());
    assert!(reopened.reminders[&1].is_visible_to(owner.account()));
    assert!(!reopened.reminders[&1].is_pending_for(owner.account()));
    assert!(next_due(&reopened, owner.account(), at).is_none());

    save(&owner, &mut board, Action::RemoveReminder { id: 1 });
    assert!(owner.snapshot(&mut reopened).unwrap().1.is_none());
    assert!(reopened.reminders.is_empty());
}

#[test]
fn reminder_roles_recipients_and_acknowledgements_apply_to_each_user() {
    use crate::{
        board::ReminderRecipient,
        calendar::{EventKind, local_time, next_due, upcoming},
    };

    let fixture = Fixture::new();
    let lead = fixture.store("lead");
    let assistant = fixture.store("aide");
    let developer = fixture.store("dev1");
    let other = fixture.store("dev2");
    let at = 1_800_000_000;
    let today = local_time(at).unwrap().date_naive();
    let mut board = Board::default();
    let schedule = |text: &str, recipient| Action::ScheduleReminder {
        text: text.into(),
        at,
        recipient,
    };

    let global = schedule("Общее", ReminderRecipient::Everyone);
    let personal = schedule(
        "Назначенное",
        ReminderRecipient::User(developer.account().into()),
    );
    assert!(reject(&developer, &mut board, global.clone()).contains("только для себя"));
    reject(
        &developer,
        &mut board,
        schedule("Чужое", ReminderRecipient::User(other.account().into())),
    );
    reject(
        &assistant,
        &mut board,
        schedule(
            "Неизвестный получатель",
            ReminderRecipient::User("missing".into()),
        ),
    );
    save(&lead, &mut board, global.clone());
    save(&assistant, &mut board, personal);
    save(
        &assistant,
        &mut board,
        schedule("Всем от помощника", ReminderRecipient::Everyone),
    );
    for (title, assignee) in [
        ("Задача на сегодня", Some(developer.account())),
        ("Задача другого участника", Some(other.account())),
        ("Задача без исполнителя", None),
    ] {
        save(
            &lead,
            &mut board,
            Action::Create {
                title: title.into(),
                description: String::new(),
                assignee: assignee.map(str::to_owned),
                deadline: Some(today),
            },
        );
    }
    assert_eq!(
        board.reminders[&2].owner.as_deref(),
        Some(developer.account())
    );
    assert!(board.reminders[&1].owner.is_none());

    reject(&other, &mut board, Action::AcknowledgeReminder { id: 2 });
    reject(&other, &mut board, Action::RemoveReminder { id: 1 });
    save(
        &developer,
        &mut board,
        Action::AcknowledgeReminder { id: 1 },
    );

    let mut reopened = Arc::new(Board::default());
    assert!(developer.snapshot(&mut reopened).unwrap().1.is_none());
    assert_eq!(next_due(&reopened, developer.account(), at).unwrap().0, 2);
    assert_eq!(next_due(&reopened, other.account(), at).unwrap().0, 1);

    let titles = |user: &Store| {
        upcoming(&reopened, user.account(), today)
            .into_iter()
            .map(|event| match event.kind {
                EventKind::Reminder(reminder, _) => reminder.text.as_str(),
                EventKind::Task(task) => task.title.as_str(),
            })
            .collect::<Vec<_>>()
    };
    assert_eq!(
        titles(&developer),
        ["Назначенное", "Всем от помощника", "Задача на сегодня"]
    );
    assert_eq!(
        titles(&other),
        ["Общее", "Всем от помощника", "Задача другого участника"]
    );
    assert_eq!(titles(&assistant), ["Общее", "Всем от помощника"]);
    assert_eq!(titles(&lead), titles(&assistant));

    save(&lead, &mut board, Action::RemoveReminder { id: 1 });
    assert!(!board.reminders.contains_key(&1));
}

#[test]
fn calendar_and_validation_are_localized_in_all_four_languages() {
    use chrono::NaiveDate;
    use eframe::egui::{CentralPanel, Context, RawInput, Shape};

    use crate::{
        i18n::Language,
        preferences::{Preferences, Theme},
    };

    let date = NaiveDate::from_ymd_opt(2026, 11, 30).unwrap();
    let board = Board::default();
    let user = crate::board::User {
        id: "test".into(),
        name: "Sample".into(),
        role: Role::Lead,
    };
    let users = std::collections::BTreeMap::new();
    for (language, settings_label, month_label, date_format) in [
        (Language::Russian, "Настройки", "Ноябрь", "30.11.2026"),
        (Language::English, "Settings", "November", "30/11/2026"),
        (Language::Spanish, "Ajustes", "Noviembre", "30/11/2026"),
        (Language::German, "Einstellungen", "November", "30.11.2026"),
    ] {
        let ctx = Context::default();
        Preferences {
            language,
            theme: Theme::Dracula,
            ..Preferences::default()
        }
        .install(&ctx);
        let mut calendar = crate::calendar::Calendar::new(date);
        let frame = ctx.run(RawInput::default(), |ctx| {
            CentralPanel::default().show(ctx, |ui| {
                ui.label(crate::i18n::Text::Settings.get(language));
                calendar.show(ui, &board, &user, &users, date, true);
            });
        });
        for label in [settings_label, month_label, date_format] {
            assert!(
                frame.shapes.iter().any(|shape| {
                    matches!(&shape.shape, Shape::Text(text) if text.galley.text().contains(label))
                }),
                "{language:?}: {label}"
            );
        }
        assert_eq!(
            crate::calendar::parse_deadline(date_format, language).unwrap(),
            Some(date)
        );
        let missing_login = board
            .validate(
                &users,
                &user,
                &Action::SetDeadline {
                    task: 81,
                    revision: 0,
                    deadline: None,
                },
            )
            .unwrap_err();
        assert_eq!(
            missing_login.localized(language),
            crate::i18n::Text::TaskMissing.get(language)
        );
    }
}

#[test]
fn archive_permissions_revisions_and_replay() {
    let dir = Fixture::new();
    let lead = dir.store("lead");
    let aide = dir.store("aide");
    let dev = dir.store("dev1");
    let mut b = Board::default();
    save(&lead, &mut b, create(None));
    let archive = Action::Archive {
        task: 1,
        revision: 1,
    };
    reject(&dev, &mut b, archive.clone());
    reject(
        &dev,
        &mut b,
        Action::Delete {
            task: 1,
            revision: 1,
        },
    );
    save(&aide, &mut b, archive.clone());
    assert!(b.tasks.is_empty());
    let restore = Action::Restore {
        task: 1,
        revision: 2,
    };
    reject(&dev, &mut b, restore.clone());
    save(&lead, &mut b, restore);
    assert_eq!(b.tasks[&1].status, Status::Idea);
    reject(&lead, &mut b, archive);
    save(
        &aide,
        &mut b,
        Action::Delete {
            task: 1,
            revision: 3,
        },
    );
    save(&lead, &mut b, create(Some("dev1")));
    reject(
        &lead,
        &mut b,
        Action::Archive {
            task: 5,
            revision: 5,
        },
    );
    reject(
        &aide,
        &mut b,
        Action::Delete {
            task: 5,
            revision: 5,
        },
    );
    for (revision, to) in [(5, Status::Doing), (6, Status::Review), (7, Status::Done)] {
        save(
            &lead,
            &mut b,
            Action::Move {
                task: 5,
                revision,
                to,
            },
        );
    }
    save(
        &lead,
        &mut b,
        Action::Archive {
            task: 5,
            revision: 8,
        },
    );
    let mut reloaded = Arc::new(Board::default());
    assert!(lead.snapshot(&mut reloaded).unwrap().1.is_none());
    assert!(reloaded.tasks.is_empty());
    assert_eq!(reloaded.archive.len(), 1);
    save(
        &aide,
        Arc::make_mut(&mut reloaded),
        Action::Restore {
            task: 5,
            revision: 9,
        },
    );
    assert_eq!(reloaded.tasks[&5].status, Status::Done);
}

#[test]
fn blockers_and_checklists_validate_edits_and_replay_history() {
    let dir = Fixture::new();
    let lead = dir.store("lead");
    let aide = dir.store("aide");
    let dev = dir.store("dev1");
    let other = dir.store("dev2");
    let mut board = Board::default();
    let block = |revision, reason: Option<&str>| Action::SetBlock {
        task: 1,
        revision,
        reason: reason.map(str::to_owned),
    };
    let add = |revision, text: &str| Action::AddCheck {
        task: 1,
        revision,
        text: text.into(),
    };
    let check = |revision, item, done| Action::SetCheck {
        task: 1,
        revision,
        item,
        done,
    };
    save(&lead, &mut board, create(Some("dev1")));
    reject(&other, &mut board, block(1, Some("Нет доступа")));
    reject(&dev, &mut board, block(1, Some(" ")));
    reject(&lead, &mut board, block(1, Some(&"я".repeat(301))));
    save(&dev, &mut board, block(1, Some("  Нет доступа ")));
    assert_eq!(board.tasks[&1].blocked.as_deref(), Some("Нет доступа"));
    reject(&lead, &mut board, move_to(2, Status::Doing));
    reject(&dev, &mut board, block(1, None));
    reject(&other, &mut board, add(2, "Получить ключ"));
    reject(&dev, &mut board, add(2, &"а".repeat(201)));
    save(&aide, &mut board, add(2, "Получить ключ"));
    reject(&other, &mut board, check(3, 3, true));
    reject(&dev, &mut board, check(3, 4, true));
    save(&dev, &mut board, check(3, 3, true));
    reject(&dev, &mut board, check(3, 3, false));
    save(&aide, &mut board, block(4, None));
    save(&dev, &mut board, move_to(5, Status::Doing));
    save(&dev, &mut board, add(6, "Лишний пункт"));
    save(
        &lead,
        &mut board,
        Action::RemoveCheck {
            task: 1,
            revision: 7,
            item: 7,
        },
    );
    save(&dev, &mut board, move_to(8, Status::Review));
    save(&lead, &mut board, move_to(9, Status::Done));
    reject(&lead, &mut board, block(10, Some("Стоп")));
    reject(&dev, &mut board, check(10, 3, false));
    save(
        &aide,
        &mut board,
        Action::Archive {
            task: 1,
            revision: 10,
        },
    );
    reject(&lead, &mut board, add(11, "Недоступно"));
    save(
        &lead,
        &mut board,
        Action::Restore {
            task: 1,
            revision: 11,
        },
    );
    let mut reopened = Arc::new(Board::default());
    assert!(lead.snapshot(&mut reopened).unwrap().1.is_none());
    let card = &reopened.tasks[&1];
    assert_eq!(card.blocked, None);
    assert_eq!(card.checklist.len(), 1);
    assert!(card.checklist[0].done);
    assert_eq!(card.checklist[0].text, "Получить ключ");
    assert_eq!(card.history, board.tasks[&1].history);
    assert_eq!(card.history.len(), 12);
    assert_eq!(card.history[1].author, "Иван");
    assert_eq!(
        card.history[3].change,
        Change::Checked("Получить ключ".into(), true)
    );
    assert_eq!(
        card.history[7].change,
        Change::Removed("Лишний пункт".into())
    );
    assert_eq!(card.history[10].change, Change::Archived);
    assert_eq!(card.history[11].change, Change::Restored);
    save(&lead, &mut board, create(None));
    save(
        &aide,
        &mut board,
        Action::SetBlock {
            task: 13,
            revision: 13,
            reason: Some("Согласование".into()),
        },
    );
    reject(
        &lead,
        &mut board,
        Action::Assign {
            task: 13,
            revision: 14,
            assignee: legacy_id("dev1"),
        },
    );
    assert_eq!(board.tasks[&13].status, Status::Idea);
}
