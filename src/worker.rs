use std::{
    collections::{BTreeMap, BTreeSet},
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
use zeroize::Zeroizing;

use crate::{
    accounts::EditAccount,
    board::{Action, Board, Result, User},
    i18n::{AppError, Text},
    storage::{Startup, Store},
};

pub enum Command {
    Setup {
        startup: Startup,
        name: String,
        secret: Zeroizing<String>,
        confirmed_reset: bool,
    },
    SignIn(Zeroizing<String>),
    SignOut,
    Refresh,
    Save(Action),
    EditAccount([u8; 24], EditAccount),
}

pub struct Update {
    pub account: Option<String>,
    pub startup: Result<Startup>,
    pub users: Result<BTreeMap<String, User>>,
    pub accounts_revision: Option<[u8; 24]>,
    pub users_without_login: BTreeSet<String>,
    pub board: Arc<Board>,
    pub sync_error: Option<AppError>,
    pub saved: Option<Result<()>>,
    pub account_saved: Option<Result<()>>,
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
            let mut account_saved = None;
            let mut sign_in_error = None;
            let session_changed = matches!(
                command,
                Command::SignIn(_) | Command::Setup { .. } | Command::SignOut
            );
            if session_changed {
                board = Arc::new(Board::default());
                store = None;
            }
            match command {
                Command::SignIn(secret) => {
                    match root.clone().and_then(|root| Store::sign_in(root, &secret)) {
                        Ok(candidate) => store = Some(candidate),
                        Err(error) => sign_in_error = Some(error),
                    }
                }
                Command::Setup {
                    startup,
                    name,
                    secret,
                    confirmed_reset,
                } => {
                    match root.clone().and_then(|root| {
                        Store::setup(root, startup, name, &secret, confirmed_reset)
                    }) {
                        Ok(candidate) => store = Some(candidate),
                        Err(error) => sign_in_error = Some(error),
                    }
                }
                Command::Save(action) => {
                    saved = Some(
                        store
                            .as_ref()
                            .ok_or_else(sign_in_required)
                            .and_then(|store| {
                                store.commit(Arc::make_mut(&mut board), Uuid::new_v4(), action)
                            }),
                    );
                }
                Command::EditAccount(revision, edit) => {
                    account_saved = Some(
                        store
                            .as_ref()
                            .ok_or_else(sign_in_required)
                            .and_then(|store| store.edit_account(revision, edit)),
                    );
                }
                Command::SignOut | Command::Refresh => {}
            }

            let mut accounts_revision = None;
            let mut users_without_login = BTreeSet::new();
            let mut sync_error = None;
            let users = match &store {
                Some(store) => store.snapshot(&mut board).map(|(accounts, error)| {
                    sync_error = error;
                    accounts_revision = Some(accounts.revision);
                    accounts
                        .roster
                        .into_iter()
                        .map(|(id, entry)| {
                            if !entry.has_login() {
                                users_without_login.insert(id.clone());
                            }
                            (id, entry.user)
                        })
                        .collect()
                }),
                None => sign_in_error.map_or_else(|| Ok(BTreeMap::new()), Err),
            };
            let account = store
                .as_ref()
                .filter(|_| users.is_ok())
                .map(|store| store.account().to_owned());
            if store.is_some() && users.is_err() {
                board = Arc::new(Board::default());
            }
            let startup = if account.is_some() {
                Ok(Startup::Ready)
            } else {
                root.as_ref()
                    .map_err(Clone::clone)
                    .and_then(|root| Store::startup(root))
            };
            let update = Update {
                account,
                startup,
                users,
                accounts_revision,
                users_without_login,
                board: board.clone(),
                sync_error,
                saved,
                account_saved,
                session_changed,
            };
            if updates.send(update).is_err() {
                break;
            }
            ctx.request_repaint();
            command = match queue.recv_timeout(Duration::from_secs(4)) {
                Ok(command) => command,
                Err(RecvTimeoutError::Timeout) => Command::Refresh,
                Err(RecvTimeoutError::Disconnected) => break,
            };
        }
    });
    (commands, inbox)
}

fn sign_in_required() -> AppError {
    Text::SignInRequired.into()
}
