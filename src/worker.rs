use std::{
    collections::BTreeMap,
    path::PathBuf,
    sync::{
        Arc,
        mpsc::{self, Receiver, RecvTimeoutError, Sender},
    },
    thread,
    time::Duration,
};

use eframe::egui::Context;
use uuid::Uuid;

use crate::{
    board::{Action, Board, Result, User},
    storage::Store,
};

pub enum Command {
    SignIn(String),
    SignOut,
    Refresh,
    Save(Action),
}

pub struct Update {
    pub login: Option<String>,
    pub users: Result<BTreeMap<String, User>>,
    pub board: Arc<Board>,
    pub sync_error: Option<String>,
    pub saved: Option<Result<()>>,
    pub session_changed: bool,
}

pub fn start(ctx: Context, root: Result<PathBuf>) -> (Sender<Command>, Receiver<Update>) {
    let (commands, queue) = mpsc::channel();
    let (updates, inbox) = mpsc::channel();
    thread::spawn(move || {
        let mut board = Arc::new(Board::default());
        let mut store: Option<Store> = None;
        let mut command = Command::Refresh;
        loop {
            let mut saved = None;
            let session_changed = matches!(command, Command::SignIn(_) | Command::SignOut);
            if session_changed {
                board = Arc::new(Board::default());
            }
            let users = match command {
                Command::SignIn(login) => {
                    store = None;
                    root.as_ref().map_err(Clone::clone).and_then(|root| {
                        let candidate = Store::new(root.clone(), login);
                        let users = candidate.users()?;
                        store = Some(candidate);
                        Ok(users)
                    })
                }
                Command::SignOut => {
                    store = None;
                    Ok(BTreeMap::new())
                }
                Command::Refresh => match &store {
                    Some(store) => store.users(),
                    None => root.as_ref().map(|_| BTreeMap::new()).map_err(Clone::clone),
                },
                Command::Save(action) => match &store {
                    Some(store) => {
                        saved =
                            Some(store.commit(Arc::make_mut(&mut board), Uuid::new_v4(), action));
                        store.users()
                    }
                    None => {
                        saved = Some(Err("Войдите, чтобы сохранить изменение.".into()));
                        Ok(BTreeMap::new())
                    }
                },
            };
            let sync_error = if users.is_ok() {
                store
                    .as_ref()
                    .and_then(|store| store.refresh(&mut board).err())
            } else {
                None
            };
            let update = Update {
                login: store.as_ref().map(|store| store.login().to_owned()),
                users,
                board: board.clone(),
                sync_error,
                saved,
                session_changed,
            };
            if updates.send(update).is_err() {
                break;
            }
            ctx.request_repaint();
            command = if store.is_some() {
                match queue.recv_timeout(Duration::from_secs(4)) {
                    Ok(command) => command,
                    Err(RecvTimeoutError::Timeout) => Command::Refresh,
                    Err(RecvTimeoutError::Disconnected) => break,
                }
            } else {
                match queue.recv() {
                    Ok(command) => command,
                    Err(_) => break,
                }
            };
        }
    });
    (commands, inbox)
}
