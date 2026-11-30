use std::{fs, path::PathBuf, process::Command, sync::Arc, thread, time::Duration};

use uuid::Uuid;

use crate::{
    board::{Action, Board, Status},
    storage::Store,
};

const USERS: &str = "\u{feff}# Пользователи\nlead | Алексей | тимлид\naide | Мария | помощник тимлида\ndev1 | Иван | разработчик\ndev2 | Ольга | разработчик\n";

struct Fixture(PathBuf);

impl Fixture {
    fn new() -> Self {
        let root = std::env::temp_dir().join(format!("kanban-test-{}", Uuid::new_v4()));
        fs::create_dir(&root).unwrap();
        fs::write(root.join("users.txt"), USERS).unwrap();
        Self(root)
    }

    fn store(&self, login: &str) -> Store {
        Store::new(self.0.clone(), login.into())
    }
}

impl Drop for Fixture {
    fn drop(&mut self) {
        fs::remove_dir_all(&self.0).ok();
    }
}

fn create(assignee: Option<&str>) -> Action {
    Action::Create {
        title: "Проверить работу доски".into(),
        description: "Текст исходной задачи".into(),
        assignee: assignee.map(str::to_string),
    }
}

fn save(store: &Store, board: &mut Board, action: Action) {
    store.commit(board, Uuid::new_v4(), action).unwrap();
}

fn reject(store: &Store, board: &mut Board, action: Action) -> String {
    store.commit(board, Uuid::new_v4(), action).unwrap_err()
}

fn assign(revision: u64, assignee: &str) -> Action {
    Action::Assign {
        task: 1,
        revision,
        assignee: assignee.into(),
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
    assert!(f.store("stranger").users().is_err());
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
    lead.refresh(&mut reopened).unwrap();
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
    fs::write(
        f.0.join("users.txt"),
        USERS.replace("dev1 | Иван | разработчик\n", ""),
    )
    .unwrap();
    assert!(reject(&dev, &mut second, move_to(2, Status::Review)).contains("dev1"));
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
    lead.refresh(&mut reopened).unwrap();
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
    lead.refresh(&mut reopened).unwrap();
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
    let store = Store::new(root.clone(), std::env::var("KANBAN_TEST_ACCOUNT").unwrap());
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
    let receive = || updates.recv_timeout(Duration::from_secs(3)).unwrap();
    assert!(receive().login.is_none());

    commands
        .send(SessionCommand::SignIn("unknown".into()))
        .unwrap();
    let refused = receive();
    assert!(refused.login.is_none());
    assert!(refused.users.unwrap_err().contains("unknown"));

    commands
        .send(SessionCommand::SignIn("lead".into()))
        .unwrap();
    let signed_in = receive();
    assert_eq!(signed_in.login.as_deref(), Some("lead"));
    assert_eq!(
        signed_in.users.unwrap()["lead"].role,
        crate::board::Role::Lead
    );

    commands
        .send(SessionCommand::Save(create(Some("dev1"))))
        .unwrap();
    assert!(receive().saved.unwrap().is_ok());

    commands.send(SessionCommand::SignOut).unwrap();
    let signed_out = receive();
    assert!(signed_out.login.is_none());
    assert!(signed_out.board.tasks.is_empty());

    commands
        .send(SessionCommand::SignIn(" dev1 ".into()))
        .unwrap();
    let developer = receive();
    assert_eq!(developer.login.as_deref(), Some("dev1"));
    assert_eq!(
        developer.users.unwrap()["dev1"].role,
        crate::board::Role::Developer
    );
    assert_eq!(developer.board.tasks.len(), 1);
    commands.send(SessionCommand::Save(create(None))).unwrap();
    assert!(receive().saved.unwrap().is_err());
}
