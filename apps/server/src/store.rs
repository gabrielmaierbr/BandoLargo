//! O banco de dados: gente, canais, mensagens e a lista dos arquivos.

use std::path::Path;

use bandolargo_hub::{
    Attached, Channel, Face, LinkPreview, Member, Post, Result, Role, Said, VoiceChannel,
};
use bandolargo_protocol::PublicKey;
use rusqlite::{Connection, OptionalExtension, Row, params};

const DAY: u64 = 24 * 3600 * 1000;
/// Quantas mensagens por página.
pub const PAGE: usize = 50;

const TABLES: &str = "
PRAGMA journal_mode = WAL;
PRAGMA synchronous = FULL;
PRAGMA foreign_keys = ON;
CREATE TABLE IF NOT EXISTS facts (name TEXT PRIMARY KEY, value TEXT NOT NULL) STRICT;
CREATE TABLE IF NOT EXISTS members (
    key TEXT PRIMARY KEY, name TEXT NOT NULL, role INTEGER NOT NULL, state INTEGER NOT NULL,
    since INTEGER NOT NULL) STRICT;
CREATE TABLE IF NOT EXISTS channels (
    id INTEGER PRIMARY KEY AUTOINCREMENT, name TEXT NOT NULL, keep_days INTEGER) STRICT;
CREATE TABLE IF NOT EXISTS messages (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    channel INTEGER NOT NULL REFERENCES channels (id) ON DELETE CASCADE,
    author TEXT NOT NULL, name TEXT NOT NULL, at INTEGER NOT NULL, arrived INTEGER NOT NULL,
    text TEXT NOT NULL, signature TEXT NOT NULL, UNIQUE (author, signature)) STRICT;
CREATE INDEX IF NOT EXISTS by_channel ON messages (channel, id);
CREATE TABLE IF NOT EXISTS files (
    sha256 TEXT PRIMARY KEY, size INTEGER NOT NULL, arrived INTEGER NOT NULL) STRICT;
CREATE TABLE IF NOT EXISTS attached (
    message INTEGER NOT NULL REFERENCES messages (id) ON DELETE CASCADE,
    position INTEGER NOT NULL, sha256 TEXT NOT NULL REFERENCES files (sha256),
    name TEXT NOT NULL, PRIMARY KEY (message, position)) STRICT;
CREATE INDEX IF NOT EXISTS by_file ON attached (sha256);
CREATE TABLE IF NOT EXISTS previews (
    message INTEGER PRIMARY KEY REFERENCES messages (id) ON DELETE CASCADE,
    link TEXT NOT NULL, title TEXT NOT NULL, picture TEXT REFERENCES files (sha256),
    signature TEXT NOT NULL) STRICT;
CREATE TABLE IF NOT EXISTS voices (
    id INTEGER PRIMARY KEY AUTOINCREMENT, name TEXT NOT NULL, secret TEXT NOT NULL,
    pass TEXT NOT NULL) STRICT;
CREATE TABLE IF NOT EXISTS faces (
    key TEXT PRIMARY KEY REFERENCES members (key) ON DELETE CASCADE,
    still TEXT NOT NULL REFERENCES files (sha256), motion TEXT REFERENCES files (sha256)) STRICT;
CREATE VIRTUAL TABLE IF NOT EXISTS words USING fts5 (
    text, content = '', contentless_delete = 1, tokenize = 'unicode61 remove_diacritics 2');
CREATE TRIGGER IF NOT EXISTS learn AFTER INSERT ON messages BEGIN
    INSERT INTO words (rowid, text) VALUES (new.id, new.text); END;
CREATE TRIGGER IF NOT EXISTS unlearn AFTER DELETE ON messages BEGIN
    DELETE FROM words WHERE rowid = old.id; END;
";

/// Em que pé está uma pessoa com o servidor.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Standing {
    Waiting,
    In(Role),
    Banned,
}

const fn role_number(role: Role) -> i64 {
    match role {
        Role::Member => 0,
        Role::Admin => 1,
        Role::Owner => 2,
    }
}

const fn role_of(number: i64) -> Role {
    match number {
        1 => Role::Admin,
        2 => Role::Owner,
        _ => Role::Member,
    }
}

/// O SQLite só tem inteiros com sinal.
fn signed(number: u64) -> i64 {
    i64::try_from(number).unwrap_or(i64::MAX)
}

pub struct Store(Connection);

type Answer<T> = rusqlite::Result<T>;

impl Store {
    pub fn open(path: &Path) -> Result<Self> {
        let store = Self(Connection::open(path)?);
        store.0.execute_batch(TABLES)?;
        Ok(store)
    }

    pub fn fact(&self, name: &str) -> Answer<Option<String>> {
        let query = "SELECT value FROM facts WHERE name = ?";
        self.0.query_row(query, [name], |row| row.get(0)).optional()
    }

    pub fn set_fact(&self, name: &str, value: &str) -> Answer<()> {
        let query =
            "INSERT INTO facts VALUES (?, ?) ON CONFLICT DO UPDATE SET value = excluded.value";
        self.0.execute(query, [name, value]).map(drop)
    }

    pub fn standing(&self, key: PublicKey) -> Answer<Option<Standing>> {
        let query = "SELECT state, role FROM members WHERE key = ?";
        self.0
            .query_row(query, [key.to_string()], |row| {
                let role = role_of(row.get(1)?);
                Ok(match row.get::<_, i64>(0)? {
                    0 => Standing::Waiting,
                    1 => Standing::In(role),
                    _ => Standing::Banned,
                })
            })
            .optional()
    }

    /// Guarda ou muda. O nome vazio deixa o que estava.
    pub fn place(&self, key: PublicKey, name: &str, standing: Standing, now: u64) -> Answer<()> {
        let (state, role) = match standing {
            Standing::Waiting => (0, 0),
            Standing::In(role) => (1, role_number(role)),
            Standing::Banned => (2, 0),
        };
        let query = "INSERT INTO members VALUES (?1, ?2, ?3, ?4, ?5) ON CONFLICT DO UPDATE SET \
            name = CASE ?2 WHEN '' THEN name ELSE ?2 END, role = ?3, state = ?4";
        self.0.execute(query, params![key.to_string(), name, role, state, signed(now)]).map(drop)
    }

    /// Passa a posse. Os dois mudam juntos: nunca há dois donos, nem nenhum.
    pub fn give(&mut self, from: PublicKey, to: PublicKey) -> Answer<()> {
        let work = self.0.transaction()?;
        for (key, role) in [(from, Role::Admin), (to, Role::Owner)] {
            let query = "UPDATE members SET role = ? WHERE key = ? AND state = 1";
            work.execute(query, params![role_number(role), key.to_string()])?;
        }
        work.commit()
    }

    pub fn forget_member(&self, key: PublicKey) -> Answer<()> {
        self.0.execute("DELETE FROM members WHERE key = ?", [key.to_string()]).map(drop)
    }

    pub fn has_owner(&self) -> Answer<bool> {
        let query = "SELECT EXISTS (SELECT 1 FROM members WHERE role = 2 AND state = 1)";
        self.0.query_row(query, [], |row| row.get(0))
    }

    /// Quem está dentro, ou quem espera.
    pub fn members(&self, waiting: bool) -> Answer<Vec<Member>> {
        let query = "SELECT key, name, role, still, motion FROM members LEFT JOIN faces USING (key) \
            WHERE state = ? ORDER BY since, key";
        let mut query = self.0.prepare_cached(query)?;
        let rows = query.query_map([i64::from(!waiting)], |row| {
            let key: Option<PublicKey> = row.get::<_, String>(0)?.parse().ok();
            let (name, role) = (row.get(1)?, role_of(row.get(2)?));
            let (still, motion): (Option<String>, _) = (row.get(3)?, row.get(4)?);
            let face = still.map(|still| Face { still, motion });
            Ok(key.map(|key| Member { key, name, role, online: false, face }))
        })?;
        rows.filter_map(Transposed::transpose_answer).collect()
    }

    pub fn set_face(&self, key: PublicKey, face: Option<&Face>) -> Answer<()> {
        let key = key.to_string();
        let Some(face) = face else {
            return self.0.execute("DELETE FROM faces WHERE key = ?", [key]).map(drop);
        };
        let query = "INSERT INTO faces VALUES (?1, ?2, ?3) \
            ON CONFLICT DO UPDATE SET still = ?2, motion = ?3";
        self.0.execute(query, params![key, face.still, face.motion]).map(drop)
    }

    /// Sem ninguém dentro: quem está em cada um não se grava.
    pub fn voices(&self) -> Answer<Vec<VoiceChannel>> {
        let query = "SELECT id, name, secret, pass FROM voices ORDER BY id";
        let mut query = self.0.prepare_cached(query)?;
        let rows = query.query_map([], |row| {
            let (id, name, secret, pass) = (row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?);
            Ok(VoiceChannel { id, name, secret, pass, people: Vec::new() })
        })?;
        rows.collect()
    }

    pub fn add_voice(&self, name: &str, secret: &str, pass: &str) -> Answer<()> {
        let query = "INSERT INTO voices (name, secret, pass) VALUES (?, ?, ?)";
        self.0.execute(query, [name, secret, pass]).map(drop)
    }

    pub fn set_voice_secret(&self, id: i64, secret: &str) -> Answer<()> {
        self.0.execute("UPDATE voices SET secret = ? WHERE id = ?", params![secret, id]).map(drop)
    }

    pub fn drop_voice(&self, id: i64) -> Answer<bool> {
        Ok(self.0.execute("DELETE FROM voices WHERE id = ?", [id])? > 0)
    }

    pub fn channels(&self) -> Answer<Vec<Channel>> {
        let query = "SELECT id, name, keep_days, \
            (SELECT coalesce(max(id), 0) FROM messages WHERE channel = channels.id) \
            FROM channels ORDER BY id";
        let mut query = self.0.prepare_cached(query)?;
        let rows = query.query_map([], |row| {
            let (id, name, keep_days, last) = (row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?);
            Ok(Channel { id, name, keep_days, last })
        })?;
        rows.collect()
    }

    pub fn add_channel(&self, name: &str) -> Answer<()> {
        self.0.execute("INSERT INTO channels (name) VALUES (?)", [name]).map(drop)
    }

    pub fn change_channel(&self, channel: &Channel) -> Answer<bool> {
        let query = "UPDATE channels SET name = ?, keep_days = ? WHERE id = ?";
        let changed =
            self.0.execute(query, params![channel.name, channel.keep_days, channel.id])?;
        Ok(changed > 0)
    }

    pub fn drop_channel(&self, id: i64) -> Answer<()> {
        // Um por um, para a busca também esquecer.
        self.0.execute("DELETE FROM messages WHERE channel = ?", [id])?;
        self.0.execute("DELETE FROM channels WHERE id = ?", [id]).map(drop)
    }

    /// Guarda a mensagem, e devolve a que já havia se ela chegar de novo.
    pub fn say(
        &mut self,
        author: PublicKey,
        name: &str,
        post: &Post,
        now: u64,
    ) -> Answer<(Said, bool)> {
        let key = author.to_string();
        let work = self.0.transaction()?;
        let query = "SELECT id FROM messages WHERE author = ? AND signature = ?";
        let old = work.query_row(query, [&key, &post.signature], |row| row.get(0)).optional()?;
        let id = match old {
            Some(id) => id,
            None => {
                let query = "INSERT INTO messages \
                    (channel, author, name, at, arrived, text, signature) VALUES (?, ?, ?, ?, ?, ?, ?)";
                let (at, now) = (signed(post.at), signed(now));
                let Post { channel, text, signature, .. } = post;
                work.execute(query, params![channel, key, name, at, now, text, signature])?;
                let id = work.last_insert_rowid();
                for (position, file) in post.files.iter().enumerate() {
                    let query = "INSERT INTO attached VALUES (?, ?, ?, ?)";
                    work.execute(query, params![id, position, file.sha256, file.name])?;
                }
                id
            }
        };
        work.commit()?;
        let said = Said { id, author, name: name.to_owned(), post: post.clone(), preview: None };
        Ok((said, old.is_none()))
    }

    fn read(&self, row: &Row<'_>) -> Answer<Option<Said>> {
        let id = row.get(0)?;
        let query = "SELECT sha256, name, size FROM attached JOIN files USING (sha256) \
            WHERE message = ? ORDER BY position";
        let mut query = self.0.prepare_cached(query)?;
        let files = query.query_map([id], |row| {
            let size = row.get::<_, i64>(2)?.unsigned_abs();
            Ok(Attached { sha256: row.get(0)?, name: row.get(1)?, size })
        })?;
        let files = files.collect::<Answer<_>>()?;
        let author: Option<PublicKey> = row.get::<_, String>(2)?.parse().ok();
        let post = Post {
            channel: row.get(1)?,
            at: row.get::<_, i64>(4)?.unsigned_abs(),
            text: row.get(5)?,
            files,
            signature: row.get(6)?,
        };
        let name = row.get(3)?;
        let query = "SELECT link, title, picture, signature FROM previews WHERE message = ?";
        let mut query = self.0.prepare_cached(query)?;
        let preview = query.query_row([id], |row| {
            let (link, title) = (row.get(0)?, row.get(1)?);
            Ok(LinkPreview { link, title, picture: row.get(2)?, signature: row.get(3)? })
        });
        let preview = preview.optional()?;
        Ok(author.map(|author| Said { id, author, name, post, preview }))
    }

    /// Uma página, da mais antiga à mais nova, e se há outras antes.
    pub fn page(&self, channel: i64, before: Option<i64>) -> Answer<(Vec<Said>, bool)> {
        let query = "SELECT id, channel, author, name, at, text, signature FROM messages \
            WHERE channel = ? AND id < ? ORDER BY id DESC LIMIT ?";
        let mut query = self.0.prepare_cached(query)?;
        let values = params![channel, before.unwrap_or(i64::MAX), PAGE + 1];
        let rows = query.query_map(values, |row| self.read(row))?;
        let mut all: Vec<_> = rows.collect::<Answer<Vec<_>>>()?;
        let more = all.len() > PAGE;
        all.truncate(PAGE);
        all.reverse();
        Ok((all.into_iter().flatten().collect(), more))
    }

    /// As mais novas com todas estas palavras, ou com o começo delas.
    pub fn search(&self, text: &str) -> Answer<Vec<Said>> {
        // Entre aspas, nada do que a pessoa digitar vira comando da busca.
        let words = text.split(|letter: char| !letter.is_alphanumeric());
        let words = words.filter(|word| !word.is_empty()).take(8);
        let words: Vec<_> = words.map(|word| format!("\"{word}\"*")).collect();
        if words.is_empty() {
            return Ok(Vec::new());
        }
        let query = "SELECT id, channel, author, name, at, text, signature FROM messages \
            WHERE id IN (SELECT rowid FROM words WHERE words MATCH ?) ORDER BY id DESC LIMIT ?";
        let mut query = self.0.prepare_cached(query)?;
        let rows = query.query_map(params![words.join(" "), PAGE], |row| self.read(row))?;
        rows.filter_map(Transposed::transpose_answer).collect()
    }

    /// A mensagem com esta assinatura, o canal dela e o texto.
    pub fn signed_by(&self, author: PublicKey, of: &str) -> Answer<Option<(i64, i64, String)>> {
        let query = "SELECT id, channel, text FROM messages WHERE author = ? AND signature = ?";
        let found = self.0.query_row(query, [&author.to_string(), of], |row| {
            Ok((row.get(0)?, row.get(1)?, row.get(2)?))
        });
        found.optional()
    }

    /// Uma só por mensagem. Falso se ela já tinha.
    pub fn set_preview(&self, message: i64, preview: &LinkPreview) -> Answer<bool> {
        let LinkPreview { link, title, picture, signature } = preview;
        let query = "INSERT INTO previews VALUES (?, ?, ?, ?, ?) ON CONFLICT DO NOTHING";
        Ok(self.0.execute(query, params![message, link, title, picture, signature])? > 0)
    }

    /// De quem é, e em que canal.
    pub fn whose(&self, id: i64) -> Answer<Option<(PublicKey, i64)>> {
        let query = "SELECT author, channel FROM messages WHERE id = ?";
        let found = self
            .0
            .query_row(query, [id], |row| Ok((row.get::<_, String>(0)?.parse().ok(), row.get(1)?)));
        Ok(found.optional()?.and_then(|(author, channel)| Some((author?, channel))))
    }

    pub fn delete(&self, id: i64) -> Answer<()> {
        self.0.execute("DELETE FROM messages WHERE id = ?", [id]).map(drop)
    }

    /// Tudo o que esta pessoa escreveu: as mensagens e os canais delas.
    pub fn erase(&self, author: PublicKey) -> Answer<Vec<(i64, i64)>> {
        let mut query =
            self.0.prepare("DELETE FROM messages WHERE author = ? RETURNING id, channel")?;
        let rows = query.query_map([author.to_string()], |row| Ok((row.get(0)?, row.get(1)?)))?;
        rows.collect()
    }

    pub fn has_file(&self, sha256: &str) -> Answer<Option<u64>> {
        let query = "SELECT size FROM files WHERE sha256 = ?";
        let size = self.0.query_row(query, [sha256], |row| row.get::<_, i64>(0)).optional()?;
        Ok(size.map(i64::unsigned_abs))
    }

    pub fn add_file(&self, sha256: &str, size: u64, now: u64) -> Answer<()> {
        let query = "INSERT INTO files VALUES (?, ?, ?) ON CONFLICT DO UPDATE SET arrived = excluded.arrived";
        self.0.execute(query, params![sha256, signed(size), signed(now)]).map(drop)
    }

    pub fn used(&self) -> Answer<u64> {
        let query = "SELECT coalesce(sum(size), 0) FROM files";
        self.0.query_row(query, [], |row| row.get::<_, i64>(0)).map(i64::unsigned_abs)
    }

    /// O que passou do prazo do canal.
    pub fn expire(&self, now: u64) -> Answer<Vec<(i64, i64)>> {
        let query = "DELETE FROM messages WHERE id IN (SELECT messages.id FROM messages \
            JOIN channels ON channels.id = channel \
            WHERE arrived < ?1 - keep_days * ?2) RETURNING id, channel";
        let mut query = self.0.prepare(query)?;
        let rows =
            query.query_map([signed(now), signed(DAY)], |row| Ok((row.get(0)?, row.get(1)?)))?;
        rows.collect()
    }

    /// Esquece os arquivos que nenhuma mensagem cita, e diz quais eram. Um que acabou de chegar
    /// ainda pode ser citado.
    pub fn drop_loose_files(&self, now: u64, patience: u64) -> Answer<Vec<String>> {
        let query = "DELETE FROM files WHERE arrived <= ? \
            AND sha256 NOT IN (SELECT sha256 FROM attached UNION SELECT still FROM faces \
            UNION SELECT motion FROM faces WHERE motion IS NOT NULL \
            UNION SELECT picture FROM previews WHERE picture IS NOT NULL) RETURNING sha256";
        let mut query = self.0.prepare(query)?;
        let rows = query.query_map([signed(now.saturating_sub(patience))], |row| row.get(0))?;
        rows.collect()
    }
}

/// Uma linha estragada não esconde as outras.
trait Transposed<T> {
    fn transpose_answer(self) -> Option<Answer<T>>;
}

impl<T> Transposed<T> for Answer<Option<T>> {
    fn transpose_answer(self) -> Option<Answer<T>> {
        self.transpose()
    }
}
