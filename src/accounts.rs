use std::collections::BTreeMap;

use argon2::{Algorithm, Argon2, Params, Version};
use chacha20poly1305::{
    XChaCha20Poly1305,
    aead::{Aead, KeyInit, Payload},
};
use serde::{Deserialize, Serialize, de::DeserializeOwned};
use sha2::{Digest, Sha256};
use uuid::Uuid;
use zeroize::{Zeroize, Zeroizing};

use crate::board::{Result, Role, User};

pub const FILE_NAME: &str = "users.txt";
pub const MAX_LOGIN: usize = 128;
pub const HEADER: &[u8] = b"KANBAN-USERS-1\n";
const WRONG_LOGIN: &str = "Неверный секретный логин. Уточните его у тимлида.";
const EXPIRED: &str = "Доступ изменился. Войдите с действующим секретным логином.";

#[derive(Serialize, Deserialize)]
struct Sealed {
    nonce: [u8; 24],
    bytes: Vec<u8>,
}

#[derive(Serialize, Deserialize)]
pub struct Vault {
    salt: [u8; 16],
    keys: BTreeMap<String, Sealed>,
    roster: Sealed,
}

#[derive(Serialize, Deserialize)]
struct AccessKey {
    account: String,
    key: [u8; 32],
}

pub struct Session {
    pub account: String,
    login_hash: String,
    credential: [u8; 24],
    key: Zeroizing<[u8; 32]>,
}

#[derive(Clone, Serialize, Deserialize)]
pub struct Entry {
    pub user: User,
    login_hash: Option<String>,
}

impl Entry {
    pub fn has_login(&self) -> bool {
        self.login_hash.is_some()
    }
}

pub type Roster = BTreeMap<String, Entry>;

pub struct Accounts {
    pub roster: Roster,
    pub revision: [u8; 24],
}

pub enum EditAccount {
    Save {
        id: Option<String>,
        name: String,
        role: Role,
        login: Zeroizing<String>,
    },
    Remove(String),
}

pub fn legacy_id(login: &str) -> String {
    hex(&Sha256::digest(
        [b"kanban-legacy-user:".as_slice(), login.as_bytes()].concat(),
    ))
}

impl Vault {
    pub fn read(bytes: &[u8]) -> Result<Self> {
        let body = bytes
            .strip_prefix(HEADER)
            .ok_or("Файл пользователей не зашифрован или имеет неизвестный формат.")?;
        serde_json::from_slice(body).map_err(|e| format!("Файл пользователей повреждён — {e}"))
    }

    pub fn write(&self) -> Result<Vec<u8>> {
        let mut bytes = HEADER.to_vec();
        serde_json::to_writer(&mut bytes, self)
            .map_err(|e| format!("Не удалось подготовить файл пользователей — {e}"))?;
        Ok(bytes)
    }

    pub fn create(
        legacy: BTreeMap<String, User>,
        name: String,
        login: &str,
    ) -> Result<(Self, Session)> {
        validate_login(login)?;
        let name = validate_name(name)?;
        let mut roster: Roster = legacy
            .into_iter()
            .map(|(login, mut user)| {
                let id = legacy_id(&login);
                user.id = id.clone();
                (
                    id,
                    Entry {
                        user,
                        login_hash: None,
                    },
                )
            })
            .collect();
        let mut matching_leads = roster
            .values()
            .filter(|entry| entry.user.role == Role::Lead && entry.user.name == name);
        let id = match (matching_leads.next(), matching_leads.next()) {
            (Some(entry), None) => entry.user.id.clone(),
            _ => Uuid::new_v4().to_string(),
        };
        let key = Zeroizing::new(random()?);
        let salt = random()?;
        let mut keys = BTreeMap::new();
        let login_hash = add_login(&mut keys, &salt, &key, &id, login)?;
        roster.insert(
            id.clone(),
            Entry {
                user: User {
                    id: id.clone(),
                    name,
                    role: Role::Lead,
                },
                login_hash: Some(login_hash.clone()),
            },
        );
        let credential = keys[&login_hash].nonce;
        let vault = Self {
            salt,
            keys,
            roster: seal(&key, b"kanban-roster-v1", &roster)?,
        };
        Ok((
            vault,
            Session {
                account: id,
                login_hash,
                credential,
                key,
            },
        ))
    }

    pub fn sign_in(&self, login: &str) -> Result<Session> {
        let login = login.trim();
        validate_login(login).map_err(|_| WRONG_LOGIN)?;
        let (login_hash, key) = derive(&self.salt, login)?;
        let slot = self.keys.get(&login_hash).ok_or(WRONG_LOGIN)?;
        let mut access: AccessKey =
            open(&key, login_hash.as_bytes(), slot).map_err(|_| WRONG_LOGIN)?;
        let key = Zeroizing::new(access.key);
        access.key.zeroize();
        let session = Session {
            account: access.account,
            login_hash,
            credential: slot.nonce,
            key,
        };
        self.accounts(&session)?;
        Ok(session)
    }

    pub fn accounts(&self, session: &Session) -> Result<Accounts> {
        if self.keys.get(&session.login_hash).map(|slot| slot.nonce) != Some(session.credential) {
            return Err(EXPIRED.into());
        }
        let roster: Roster = open(&session.key, b"kanban-roster-v1", &self.roster)?;
        if roster
            .get(&session.account)
            .and_then(|entry| entry.login_hash.as_deref())
            != Some(&session.login_hash)
        {
            return Err(EXPIRED.into());
        }
        Ok(Accounts {
            roster,
            revision: self.roster.nonce,
        })
    }

    pub fn edit(&mut self, session: &Session, revision: [u8; 24], edit: EditAccount) -> Result<()> {
        let mut accounts = self.accounts(session)?;
        if accounts.roster[&session.account].user.role != Role::Lead {
            return Err("Управлять пользователями может только тимлид.".into());
        }
        if revision != accounts.revision {
            return Err("Список пользователей уже изменился. Откройте форму заново.".into());
        }
        let roster = &mut accounts.roster;
        match edit {
            EditAccount::Save {
                id,
                name,
                role,
                login,
            } => {
                let name = validate_name(name)?;
                let id = match id {
                    Some(id) if roster.contains_key(&id) => id,
                    Some(_) => return Err("Пользователь уже удалён.".into()),
                    None => Uuid::new_v4().to_string(),
                };
                let previous = roster.get(&id).and_then(|entry| entry.login_hash.clone());
                let login_hash = if login.trim().is_empty() {
                    previous
                } else {
                    validate_login(&login)?;
                    if let Some(previous) = previous {
                        self.keys.remove(&previous);
                    }
                    Some(add_login(
                        &mut self.keys,
                        &self.salt,
                        &session.key,
                        &id,
                        &login,
                    )?)
                };
                if login_hash.is_none() && !roster.contains_key(&id) {
                    return Err("Задайте секретный логин для нового пользователя.".into());
                }
                roster.insert(
                    id.clone(),
                    Entry {
                        user: User { id, name, role },
                        login_hash,
                    },
                );
            }
            EditAccount::Remove(id) => {
                let entry = roster.remove(&id).ok_or("Пользователь уже удалён.")?;
                if let Some(login_hash) = entry.login_hash {
                    self.keys.remove(&login_hash);
                }
            }
        }
        if !roster
            .values()
            .any(|entry| entry.user.role == Role::Lead && entry.has_login())
        {
            return Err(
                "На доске должен остаться хотя бы один тимлид с действующим логином.".into(),
            );
        }
        self.roster = seal(&session.key, b"kanban-roster-v1", roster)?;
        Ok(())
    }
}

fn validate_login(login: &str) -> Result<()> {
    let login = login.trim();
    if login.is_empty() {
        return Err("Введите секретный логин.".into());
    }
    if login.chars().count() > MAX_LOGIN {
        return Err(format!(
            "Секретный логин может содержать до {MAX_LOGIN} символов."
        ));
    }
    Ok(())
}

fn validate_name(name: String) -> Result<String> {
    let name = name.trim();
    if name.is_empty() || name.chars().count() > 100 {
        return Err("Имя должно содержать от 1 до 100 символов.".into());
    }
    Ok(name.into())
}

fn add_login(
    keys: &mut BTreeMap<String, Sealed>,
    salt: &[u8; 16],
    roster_key: &[u8; 32],
    id: &str,
    login: &str,
) -> Result<String> {
    let (login_hash, key) = derive(salt, login.trim())?;
    if keys.contains_key(&login_hash) {
        return Err("Этот секретный логин уже используется.".into());
    }
    let mut access = AccessKey {
        account: id.into(),
        key: *roster_key,
    };
    let sealed = seal(&key, login_hash.as_bytes(), &access);
    access.key.zeroize();
    keys.insert(login_hash.clone(), sealed?);
    Ok(login_hash)
}

fn derive(salt: &[u8; 16], login: &str) -> Result<(String, Zeroizing<[u8; 32]>)> {
    // The stored lookup hash and the wrapping key use separate parts of the KDF output.
    let mut material = Zeroizing::new([0; 64]);
    let params = Params::new(19 * 1024, 2, 1, Some(64))
        .map_err(|e| format!("Не удалось настроить хэширование логина — {e}"))?;
    Argon2::new(Algorithm::Argon2id, Version::V0x13, params)
        .hash_password_into(login.as_bytes(), salt, material.as_mut())
        .map_err(|e| format!("Не удалось получить ключ из логина — {e}"))?;
    let mut key = Zeroizing::new([0; 32]);
    key.copy_from_slice(&material[32..]);
    Ok((hex(&material[..32]), key))
}

fn seal(key: &[u8; 32], context: &[u8], value: &impl Serialize) -> Result<Sealed> {
    let nonce = random()?;
    let plaintext = Zeroizing::new(serde_json::to_vec(value).map_err(|e| e.to_string())?);
    let bytes = XChaCha20Poly1305::new(key.into())
        .encrypt(
            (&nonce).into(),
            Payload {
                msg: &plaintext,
                aad: context,
            },
        )
        .map_err(|_| "Не удалось зашифровать файл пользователей.")?;
    Ok(Sealed { nonce, bytes })
}

fn open<T: DeserializeOwned>(key: &[u8; 32], context: &[u8], sealed: &Sealed) -> Result<T> {
    let plaintext = Zeroizing::new(
        XChaCha20Poly1305::new(key.into())
            .decrypt(
                (&sealed.nonce).into(),
                Payload {
                    msg: &sealed.bytes,
                    aad: context,
                },
            )
            .map_err(|_| "Не удалось расшифровать файл пользователей.")?,
    );
    serde_json::from_slice(&plaintext).map_err(|e| format!("Файл пользователей повреждён — {e}"))
}

fn random<const N: usize>() -> Result<[u8; N]> {
    let mut bytes = [0; N];
    getrandom::fill(&mut bytes)
        .map_err(|e| format!("Не удалось получить случайные данные — {e}"))?;
    Ok(bytes)
}

fn hex(bytes: &[u8]) -> String {
    use std::fmt::Write;
    let mut encoded = String::with_capacity(bytes.len() * 2);
    for byte in bytes {
        let _ = write!(encoded, "{byte:02x}");
    }
    encoded
}
