use std::{
    collections::BTreeMap,
    fs::{self, File, OpenOptions, TryLockError},
    io::{self, Write},
    path::{Path, PathBuf},
    thread,
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};

use uuid::Uuid;

use zeroize::Zeroizing;

use crate::{
    accounts::{Accounts, EditAccount, FILE_NAME, HEADER, Session, Vault, legacy_id},
    board::{Action, Board, Event, Result, User, parse_users},
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Startup {
    Ready,
    New { reset: bool },
    Legacy,
}

enum Configuration {
    Encrypted,
    Legacy(BTreeMap<String, User>),
    Missing,
}

pub struct Store {
    root: PathBuf,
    session: Session,
}

impl Store {
    pub fn startup(root: &Path) -> Result<Startup> {
        match configuration(root)? {
            Configuration::Encrypted => Ok(Startup::Ready),
            Configuration::Legacy(_) => Ok(Startup::Legacy),
            Configuration::Missing => Ok(Startup::New {
                reset: directory_exists(&root.join("board-data"))?
                    || directory_exists(&root.join("board-data.reset"))?,
            }),
        }
    }

    pub fn setup(
        root: PathBuf,
        startup: Startup,
        name: String,
        login: &str,
        confirmed_reset: bool,
    ) -> Result<Self> {
        let _lock = folder_lock(&root, true)?;
        let journal = root.join("board-data");
        let discarded = root.join("board-data.reset");
        let (legacy, replacing) = match (startup, configuration(&root)?) {
            (Startup::Legacy, Configuration::Legacy(users)) => (users, true),
            (Startup::New { .. }, Configuration::Missing) => (BTreeMap::new(), false),
            _ => return Err("Настройка уже изменилась. Проверьте состояние и повторите.".into()),
        };
        let journal_exists = !replacing && directory_exists(&journal)?;
        let discarded_exists = !replacing && directory_exists(&discarded)?;
        if (journal_exists || discarded_exists) && !confirmed_reset {
            return Err("Подтвердите удаление старых данных доски.".into());
        }
        if journal_exists && discarded_exists {
            return Err("Найдены board-data и незавершённый сброс board-data.reset. Переместите один из каталогов из общей папки и повторите настройку.".into());
        }

        let (vault, session) = Vault::create(legacy, name, login)?;
        let target = root.join(FILE_NAME);
        let bytes = vault.write()?;
        // Stage the old journal on the same share before publishing the new roster.
        if journal_exists {
            fs::rename(&journal, &discarded)
                .map_err(|e| format!("Не удалось подготовить удаление старой доски — {e}"))?;
        }
        if let Err(error) = write_users(&target, &bytes, replacing) {
            if journal_exists
                && matches!(fs::symlink_metadata(&target), Err(e) if e.kind() == io::ErrorKind::NotFound)
            {
                fs::rename(&discarded, &journal)
                    .map_err(|e| format!("{error} Не удалось вернуть старую доску — {e}"))?;
            }
            return Err(error);
        }
        if journal_exists || discarded_exists {
            remove_discarded(&discarded)?;
        }
        Ok(Self { root, session })
    }

    pub fn sign_in(root: PathBuf, login: &str) -> Result<Self> {
        let session = read_vault(&root)?.sign_in(login)?;
        let store = Self { root, session };
        let discarded = store.root.join("board-data.reset");
        if directory_exists(&discarded)? {
            let _lock = folder_lock(&store.root, true)?;
            let accounts = store.accounts()?;
            if accounts.roster[store.account()].user.role == crate::board::Role::Lead
                && directory_exists(&discarded)?
            {
                remove_discarded(&discarded)?;
            }
        }
        Ok(store)
    }

    pub fn accounts(&self) -> Result<Accounts> {
        read_vault(&self.root)?.accounts(&self.session)
    }

    pub fn edit_account(&self, revision: [u8; 24], edit: EditAccount) -> Result<()> {
        let _lock = folder_lock(&self.root, true)?;
        let mut vault = read_vault(&self.root)?;
        vault.edit(&self.session, revision, edit)?;
        write_users(&self.root.join(FILE_NAME), &vault.write()?, true)
    }

    pub fn account(&self) -> &str {
        &self.session.account
    }

    fn journal(&self) -> PathBuf {
        self.root.join("board-data")
    }

    fn event_path(&self, number: u64) -> PathBuf {
        self.journal().join(format!("{number:020}.json"))
    }

    fn load_event(&self, number: u64) -> Result<Option<Event>> {
        let path = self.event_path(number);
        match fs::read(&path) {
            Ok(bytes) => {
                let mut event: Event = serde_json::from_slice(&bytes)
                    .map_err(|e| format!("Ошибка в записи доски №{number} — {e}"))?;
                if event.format == 1 {
                    event.format = 2;
                    event.actor = legacy_id(&event.actor);
                    match &mut event.action {
                        Action::Create {
                            assignee: Some(id), ..
                        }
                        | Action::Assign { assignee: id, .. } => {
                            *id = legacy_id(id);
                        }
                        _ => {}
                    }
                }
                Ok(Some(event))
            }
            Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(None),
            Err(e) => Err(format!("Ошибка чтения записи №{number} — {e}")),
        }
    }

    fn catch_up(&self, board: &mut Board) -> Result<()> {
        while let Some(event) = self.load_event(board.revision + 1)? {
            board.apply(event)?;
        }
        Ok(())
    }

    pub fn snapshot(
        &self,
        board: &mut std::sync::Arc<Board>,
    ) -> Result<(Accounts, Option<String>)> {
        let _lock = folder_lock(&self.root, false)?;
        let accounts = self.accounts()?;
        Ok((accounts, self.refresh(board).err()))
    }

    fn refresh(&self, board: &mut std::sync::Arc<Board>) -> Result<()> {
        // Read the directory as well so an unavailable drive does not look like an empty board.
        match fs::metadata(self.journal()) {
            Ok(info) if info.is_dir() => {
                while let Some(event) = self.load_event(board.revision + 1)? {
                    std::sync::Arc::make_mut(board).apply(event)?;
                }
                Ok(())
            }
            Err(e) if e.kind() == io::ErrorKind::NotFound && board.revision == 0 => {
                fs::metadata(&self.root)
                    .map(|_| ())
                    .map_err(|e| format!("Общая папка недоступна — {e}"))
            }
            Ok(_) => Err("В общей папке board-data должен быть каталогом.".into()),
            Err(e) => Err(format!("Не удалось открыть board-data — {e}")),
        }
    }

    pub fn commit(&self, board: &mut Board, request: Uuid, action: Action) -> Result<()> {
        let _lock = folder_lock(&self.root, true)?;
        let accounts = self.accounts()?;
        let users: BTreeMap<_, _> = accounts
            .roster
            .into_iter()
            .map(|(id, entry)| (id, entry.user))
            .collect();
        let actor = &users[self.account()];
        fs::create_dir_all(self.journal())
            .map_err(|e| format!("Не удалось создать board-data — {e}"))?;
        self.catch_up(board)?;
        board.validate(&users, actor, &action)?;
        let event = Event {
            format: 2,
            number: board.revision + 1,
            request,
            actor: actor.id.clone(),
            author: actor.name.clone(),
            time: SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .map_err(|e| e.to_string())?
                .as_secs() as i64,
            action,
        };
        self.publish(&event)?;
        board.apply(event)
    }

    fn publish(&self, event: &Event) -> Result<()> {
        let temp = self.journal().join(format!(".{}.tmp", event.request));
        let final_path = self.event_path(event.number);
        let mut file = OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&temp)
            .map_err(|e| format!("Не удалось подготовить запись — {e}"))?;
        let written = (|| -> io::Result<()> {
            serde_json::to_writer(&mut file, event)?;
            file.write_all(b"\n")?;
            file.sync_all()
        })();
        drop(file);
        let published = written.and_then(|()| publish_file(&temp, &final_path));
        let _ = fs::remove_file(&temp);
        if let Err(e) = published {
            // A server may have accepted the rename before the connection was interrupted.
            if self
                .load_event(event.number)
                .ok()
                .flatten()
                .is_some_and(|saved| saved.request == event.request)
            {
                return Ok(());
            }
            return Err(format!(
                "Сохранение не подтверждено — {e}. После обновления проверьте, появилось ли изменение."
            ));
        }
        Ok(())
    }
}

fn read_vault(root: &Path) -> Result<Vault> {
    let bytes = Zeroizing::new(
        fs::read(root.join(FILE_NAME))
            .map_err(|e| format!("Не удалось открыть файл пользователей — {e}"))?,
    );
    Vault::read(&bytes)
}

fn configuration(root: &Path) -> Result<Configuration> {
    let path = root.join(FILE_NAME);
    match fs::read(&path) {
        Ok(bytes) if bytes.starts_with(HEADER) => {
            Vault::read(&bytes).map(|_| Configuration::Encrypted)
        }
        Ok(bytes) => {
            let bytes = Zeroizing::new(bytes);
            let text = std::str::from_utf8(&bytes)
                .map_err(|_| "Не удалось распознать формат файла пользователей.")?;
            parse_users(text).map(Configuration::Legacy)
        }
        Err(e) if e.kind() == io::ErrorKind::NotFound => {
            fs::metadata(root).map_err(|e| format!("Общая папка недоступна — {e}"))?;
            match fs::symlink_metadata(path) {
                Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(Configuration::Missing),
                Err(e) => Err(format!("Не удалось проверить файл пользователей — {e}")),
                Ok(_) => Err("Файл пользователей существует, но недоступен для чтения.".into()),
            }
        }
        Err(e) => Err(format!("Не удалось открыть файл пользователей — {e}")),
    }
}

fn directory_exists(path: &Path) -> Result<bool> {
    match fs::symlink_metadata(path) {
        Ok(metadata) if metadata.is_dir() => Ok(true),
        Ok(_) => Err(format!("{} должен быть каталогом.", path.display())),
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(false),
        Err(e) => Err(format!("Не удалось проверить {} — {e}", path.display())),
    }
}

fn write_users(target: &Path, bytes: &[u8], replace: bool) -> Result<()> {
    let temp = target.with_file_name(format!(".users-{}.tmp", Uuid::new_v4()));
    let result = (|| -> io::Result<()> {
        let mut file = OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&temp)?;
        file.write_all(bytes)?;
        file.sync_all()?;
        drop(file);
        if replace {
            replace_file(&temp, target)
        } else {
            publish_file(&temp, target)
        }
    })();
    let _ = fs::remove_file(&temp);
    match result {
        Ok(()) => Ok(()),
        // The server might have published the file before the connection dropped.
        Err(_) if fs::read(target).is_ok_and(|saved| saved == bytes) => Ok(()),
        Err(e) => Err(format!("Не удалось сохранить файл пользователей — {e}")),
    }
}

fn remove_discarded(path: &Path) -> Result<()> {
    fs::remove_dir_all(path).map_err(|e| {
        format!("Не удалось удалить старую доску — {e}. Проверьте доступ к board-data.reset и повторите вход тимлида.")
    })
}

fn folder_lock(root: &Path, exclusive: bool) -> Result<File> {
    let lock = lock_file(&root.join("kanban.lock"))
        .map_err(|e| format!("Блокировка записи недоступна — {e}"))?;
    let start = Instant::now();
    loop {
        let result = if exclusive {
            lock.try_lock()
        } else {
            lock.try_lock_shared()
        };
        match result {
            Ok(()) => return Ok(lock),
            Err(TryLockError::WouldBlock) if start.elapsed() < Duration::from_secs(3) => {
                thread::sleep(Duration::from_millis(75));
            }
            Err(TryLockError::WouldBlock) => {
                return Err("Доска занята. Повторите сохранение через несколько секунд.".into());
            }
            Err(TryLockError::Error(e)) => {
                return Err(format!("Не удалось заблокировать запись — {e}"));
            }
        }
    }
}

fn lock_file(path: &Path) -> io::Result<File> {
    let mut options = OpenOptions::new();
    options.read(true).write(true).create(true).truncate(false);
    #[cfg(windows)]
    {
        use std::os::windows::fs::OpenOptionsExt;
        options.share_mode(3); // Share reads and writes, prevent deletion while open.
    }
    options.open(path)
}

#[cfg(windows)]
fn publish_file(temp: &Path, target: &Path) -> io::Result<()> {
    move_file(temp, target, false)
}

#[cfg(windows)]
fn replace_file(temp: &Path, target: &Path) -> io::Result<()> {
    move_file(temp, target, true)
}

#[cfg(windows)]
fn move_file(temp: &Path, target: &Path, replace: bool) -> io::Result<()> {
    use std::os::windows::ffi::OsStrExt;
    use windows_sys::Win32::Storage::FileSystem::{
        MOVEFILE_REPLACE_EXISTING, MOVEFILE_WRITE_THROUGH, MoveFileExW,
    };

    let from: Vec<_> = temp.as_os_str().encode_wide().chain([0]).collect();
    let to: Vec<_> = target.as_os_str().encode_wide().chain([0]).collect();
    let mut flags = MOVEFILE_WRITE_THROUGH;
    if replace {
        flags |= MOVEFILE_REPLACE_EXISTING;
    }
    // Both paths are NUL-terminated and remain valid throughout the call.
    if unsafe { MoveFileExW(from.as_ptr(), to.as_ptr(), flags) } == 0 {
        return Err(io::Error::last_os_error());
    }
    Ok(())
}

#[cfg(not(windows))]
fn publish_file(temp: &Path, target: &Path) -> io::Result<()> {
    fs::hard_link(temp, target)
}

#[cfg(not(windows))]
fn replace_file(temp: &Path, target: &Path) -> io::Result<()> {
    fs::rename(temp, target)
}
