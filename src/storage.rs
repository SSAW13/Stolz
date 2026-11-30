use std::{
    collections::BTreeMap,
    fs::{self, File, OpenOptions, TryLockError},
    io::{self, Write},
    path::{Path, PathBuf},
    thread,
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};

use uuid::Uuid;

use crate::board::{Action, Board, Event, Result, User, normalize_login, parse_users};

pub struct Store {
    root: PathBuf,
    login: String,
}

impl Store {
    pub fn new(root: PathBuf, login: String) -> Self {
        Self {
            root,
            login: normalize_login(&login),
        }
    }

    pub fn users(&self) -> Result<BTreeMap<String, User>> {
        let file = self.root.join("users.txt");
        let text = fs::read_to_string(&file).map_err(|e| format!("{} — {e}", file.display()))?;
        let users = parse_users(&text)?;
        if !users.contains_key(&self.login) {
            return Err(format!("Логин «{}» не найден в users.txt.", self.login));
        }
        Ok(users)
    }

    pub fn login(&self) -> &str {
        &self.login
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
            Ok(bytes) => serde_json::from_slice(&bytes)
                .map(Some)
                .map_err(|e| format!("Ошибка в записи доски №{number} — {e}")),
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

    pub fn refresh(&self, board: &mut std::sync::Arc<Board>) -> Result<()> {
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
        fs::create_dir_all(self.journal())
            .map_err(|e| format!("Не удалось создать board-data — {e}"))?;
        let lock_path = self.journal().join("write.lock");
        let lock =
            lock_file(&lock_path).map_err(|e| format!("Блокировка записи недоступна — {e}"))?;
        let start = Instant::now();
        loop {
            match lock.try_lock() {
                Ok(()) => break,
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

        self.catch_up(board)?;
        let users = self.users()?;
        let actor = &users[&self.login];
        board.validate(&users, actor, &action)?;
        let event = Event {
            format: 1,
            number: board.revision + 1,
            request,
            actor: actor.login.clone(),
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
    use std::os::windows::ffi::OsStrExt;
    use windows_sys::Win32::Storage::FileSystem::{MOVEFILE_WRITE_THROUGH, MoveFileExW};

    let from: Vec<_> = temp.as_os_str().encode_wide().chain([0]).collect();
    let to: Vec<_> = target.as_os_str().encode_wide().chain([0]).collect();
    // Both paths are NUL-terminated and remain valid throughout the call.
    if unsafe { MoveFileExW(from.as_ptr(), to.as_ptr(), MOVEFILE_WRITE_THROUGH) } == 0 {
        return Err(io::Error::last_os_error());
    }
    Ok(())
}

#[cfg(not(windows))]
fn publish_file(temp: &Path, target: &Path) -> io::Result<()> {
    fs::hard_link(temp, target)
}
