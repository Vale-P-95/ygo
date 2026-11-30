//! The match log: matches played with a deck, each with a snapshot of the
//! list it was played with, so that versions of the deck can be compared.
//! Also reads and writes the log as CSV.

use std::collections::BTreeMap;

use rusqlite::params;
use serde::{Deserialize, Serialize};

use crate::deck::Deck;
use crate::userdb::UserStore;
use crate::Error;

/// One logged match.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MatchEntry {
    #[serde(default)]
    pub id: Option<i64>,
    pub deck_id: Option<i64>,
    /// Name of the deck when the match was logged.
    #[serde(default)]
    pub deck_name: String,
    /// Fingerprint of the list played (see [`DeckList::version`]).
    #[serde(default)]
    pub version: String,
    /// Local date and time, "YYYY-MM-DD HH:MM"; now when empty.
    #[serde(default)]
    pub played_at: String,
    #[serde(default)]
    pub opponent: String,
    /// Went first in game 1 (`None` when not recorded).
    pub first: Option<bool>,
    /// Each game in order, "W", "L" or "D": "WLW".
    #[serde(default)]
    pub games: String,
    /// The match, "W", "L" or "D"; worked out from the games when empty.
    #[serde(default)]
    pub result: String,
    #[serde(default)]
    pub tags: Vec<String>,
    #[serde(default)]
    pub notes: String,
    /// How the match got into the log: "manual" (typed or imported) or
    /// "auto" (recognised from the game window).
    #[serde(default = "manual")]
    pub source: String,
    /// Your opening hand in game 1, one id per copy; empty when not recorded.
    #[serde(default)]
    pub opening_hand: Vec<u32>,
}

fn manual() -> String {
    "manual".into()
}

/// Who did something in a match.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Side {
    Me,
    Opp,
}

/// What happened to a card.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum EventKind {
    /// Drawn (only your own cards can be seen drawn).
    Draw,
    Activate,
    Summon,
    /// Set face-down.
    Set,
}

/// One thing that happened in a match, in the order it was seen.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MatchEvent {
    /// Game of the match, from 1.
    #[serde(default = "first_game")]
    pub game: u32,
    /// Turn of the game, from 1.
    pub turn: u32,
    pub side: Side,
    pub card: u32,
    pub kind: EventKind,
    /// Index (in the match's events) of the event this one responds to in a chain.
    #[serde(default)]
    pub chain_to: Option<u32>,
    /// How sure the recognition was, 0 to 1; 1 for events typed by hand.
    #[serde(default = "certain")]
    pub confidence: f64,
}

fn first_game() -> u32 {
    1
}

fn certain() -> f64 {
    1.0
}

impl Side {
    fn as_str(self) -> &'static str {
        match self {
            Side::Me => "me",
            Side::Opp => "opp",
        }
    }

    fn parse(s: &str) -> Self {
        if s == "opp" {
            Side::Opp
        } else {
            Side::Me
        }
    }
}

impl EventKind {
    fn as_str(self) -> &'static str {
        match self {
            EventKind::Draw => "draw",
            EventKind::Activate => "activate",
            EventKind::Summon => "summon",
            EventKind::Set => "set",
        }
    }

    fn parse(s: &str) -> Option<Self> {
        Some(match s {
            "draw" => EventKind::Draw,
            "activate" => EventKind::Activate,
            "summon" => EventKind::Summon,
            "set" => EventKind::Set,
            _ => return None,
        })
    }
}

/// Checks that the events of a match can be stored: turns from 1, chains to an earlier event.
fn check_events(events: &[MatchEvent]) -> Result<(), Error> {
    for (i, e) in events.iter().enumerate() {
        let bad = |why: &str| Err(Error::Data(format!("evento {}: {why}", i + 1)));
        if e.game == 0 || e.turn == 0 {
            return bad("game e turno partono da 1");
        }
        if e.chain_to.is_some_and(|c| c as usize >= i) {
            return bad("risponde a un evento che non viene prima");
        }
        if !(0.0..=1.0).contains(&e.confidence) {
            return bad("confidenza fuori da 0-1");
        }
    }
    Ok(())
}

/// The cards a match was played with.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct DeckList {
    pub main: Vec<u32>,
    pub extra: Vec<u32>,
    pub side: Vec<u32>,
}

impl DeckList {
    pub fn of(deck: &Deck) -> Self {
        Self { main: deck.main.clone(), extra: deck.extra.clone(), side: deck.side.clone() }
    }

    pub fn is_empty(&self) -> bool {
        self.main.is_empty() && self.extra.is_empty() && self.side.is_empty()
    }

    /// Short fingerprint of the list: the same cards give the same version,
    /// whatever their order. FNV-1a, so it never changes between builds.
    pub fn version(&self) -> String {
        let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
        for zone in [&self.main, &self.extra, &self.side] {
            let mut ids = zone.clone();
            ids.sort_unstable();
            for byte in ids.iter().flat_map(|id| id.to_le_bytes()).chain([0xff; 4]) {
                hash ^= byte as u64;
                hash = hash.wrapping_mul(0x0100_0000_01b3);
            }
        }
        format!("{:08x}", (hash >> 32) as u32 ^ hash as u32)
    }

    /// Cards added (positive) and taken out (negative) going from `self` to `newer`, by zone.
    pub fn changes(&self, newer: &DeckList) -> Vec<CardChange> {
        let count = |ids: &[u32]| {
            let mut out = BTreeMap::<u32, i32>::new();
            ids.iter().for_each(|id| *out.entry(*id).or_default() += 1);
            out
        };
        let mut out = Vec::new();
        for (zone, old, new) in [("main", &self.main, &newer.main), ("extra", &self.extra, &newer.extra), ("side", &self.side, &newer.side)]
        {
            let (old, new) = (count(old), count(new));
            let ids: std::collections::BTreeSet<u32> = old.keys().chain(new.keys()).copied().collect();
            for id in ids {
                let delta = new.get(&id).copied().unwrap_or(0) - old.get(&id).copied().unwrap_or(0);
                if delta != 0 {
                    out.push(CardChange { id, zone: zone.to_owned(), delta });
                }
            }
        }
        out
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct CardChange {
    pub id: u32,
    pub zone: String,
    pub delta: i32,
}

/// The outcome of a match from its games: more wins than losses is a win.
pub fn match_result(games: &str) -> char {
    let wins = games.chars().filter(|&c| c == 'W').count();
    let losses = games.chars().filter(|&c| c == 'L').count();
    match wins.cmp(&losses) {
        std::cmp::Ordering::Greater => 'W',
        std::cmp::Ordering::Less => 'L',
        std::cmp::Ordering::Equal => 'D',
    }
}

/// "W", "L" or "D" from the ways a result can be written (English or Italian).
fn outcome(s: &str) -> Option<char> {
    match s.trim().to_lowercase().as_str() {
        "w" | "win" | "won" | "v" | "vittoria" | "vinta" | "1" => Some('W'),
        "l" | "loss" | "lost" | "s" | "sconfitta" | "persa" | "0" => Some('L'),
        "d" | "draw" | "p" | "pareggio" | "pari" => Some('D'),
        _ => None,
    }
}

/// Games as "WLW", from "WLW", "VSV", "W L W" or "W-L-W".
fn parse_games(s: &str) -> Result<String, Error> {
    let s = s.trim();
    let parts: Vec<&str> = if s.contains([' ', '-', '/', ',']) {
        s.split([' ', '-', '/', ',']).filter(|p| !p.is_empty()).collect()
    } else {
        s.split("").filter(|p| !p.is_empty()).collect()
    };
    let games: Option<String> = parts.iter().map(|p| outcome(p)).collect();
    match games {
        Some(g) if g.len() <= 3 => Ok(g),
        _ => Err(Error::Data(format!("game non validi: «{s}» (usa W, L, D)"))),
    }
}

/// A date as "YYYY-MM-DD HH:MM", from that form, ISO ("T", seconds) or the
/// Italian day first (31/12/2026, 31.12.2026, 31-12-26), with an optional
/// time: the log is sorted by this text, so every date must have one form.
pub(crate) fn canonical_date(s: &str) -> Option<String> {
    let s = s.trim();
    let (date, time) = match s.split_once([' ', 'T']) {
        Some((d, t)) => (d, t.trim()),
        None => (s, ""),
    };
    let num = |p: &str| (!p.is_empty() && p.len() <= 4 && p.bytes().all(|b| b.is_ascii_digit())).then(|| p.parse::<u32>().ok()).flatten();
    let parts: Vec<&str> = date.split(['-', '/', '.']).collect();
    let [a, b, c] = parts[..] else { return None };
    let (year, month, day) = if a.len() == 4 { (num(a)?, num(b)?, num(c)?) } else { (num(c)?, num(b)?, num(a)?) };
    let year = if year < 100 { 2000 + year } else { year };
    let days = match month {
        2 if year % 4 == 0 && (year % 100 != 0 || year % 400 == 0) => 29,
        2 => 28,
        4 | 6 | 9 | 11 => 30,
        1..=12 => 31,
        _ => return None,
    };
    if !(1..=days).contains(&day) || !(1900..=9999).contains(&year) {
        return None;
    }
    let (hour, minute) = match time.split(':').collect::<Vec<_>>()[..] {
        [""] => (0, 0),
        [h, m] | [h, m, _] => (num(h)?, num(m)?),
        _ => return None,
    };
    (hour < 24 && minute < 60).then(|| format!("{year:04}-{month:02}-{day:02} {hour:02}:{minute:02}"))
}

/// Checks a match and fills in its result.
fn normalized(entry: &MatchEntry) -> Result<MatchEntry, Error> {
    let played_at = match entry.played_at.trim() {
        "" => String::new(),
        d => canonical_date(d).ok_or_else(|| Error::Data(format!("data non valida: «{d}» (usa AAAA-MM-GG o GG/MM/AAAA)")))?,
    };
    let games = parse_games(&entry.games)?;
    let result = match entry.result.trim() {
        "" if games.is_empty() => return Err(Error::Data("indica il risultato della partita".into())),
        "" => match_result(&games),
        r => outcome(r).ok_or_else(|| Error::Data(format!("risultato non valido: «{r}»")))?,
    };
    let mut tags: Vec<String> = Vec::new();
    for t in entry.tags.iter().map(|t| t.trim()).filter(|t| !t.is_empty()) {
        if !tags.iter().any(|x| x.eq_ignore_ascii_case(t)) {
            tags.push(t.to_owned());
        }
    }
    let source = match entry.source.trim() {
        "" | "manual" => "manual",
        "auto" => "auto",
        s => return Err(Error::Data(format!("origine non valida: «{s}»"))),
    };
    Ok(MatchEntry {
        source: source.to_owned(),
        games,
        result: result.to_string(),
        opponent: entry.opponent.trim().to_owned(),
        played_at,
        notes: entry.notes.trim().to_owned(),
        tags,
        ..entry.clone()
    })
}

const COLUMNS: &str = "id, deck_id, deck_name, deck_hash, played_at, opponent, first, games, result, tags, notes, source, opening_hand";

fn row(r: &rusqlite::Row) -> rusqlite::Result<MatchEntry> {
    Ok(MatchEntry {
        id: r.get(0)?,
        deck_id: r.get(1)?,
        deck_name: r.get(2)?,
        version: r.get(3)?,
        played_at: r.get(4)?,
        opponent: r.get(5)?,
        first: r.get(6)?,
        games: r.get(7)?,
        result: r.get(8)?,
        tags: serde_json::from_str(&r.get::<_, String>(9)?).unwrap_or_default(),
        notes: r.get(10)?,
        source: r.get(11)?,
        opening_hand: serde_json::from_str(&r.get::<_, String>(12)?).unwrap_or_default(),
    })
}

fn event_row(r: &rusqlite::Row) -> rusqlite::Result<(i64, MatchEvent)> {
    let kind: String = r.get(5)?;
    Ok((
        r.get(0)?,
        MatchEvent {
            game: r.get(1)?,
            turn: r.get(2)?,
            side: Side::parse(&r.get::<_, String>(3)?),
            card: r.get(4)?,
            // Kinds are written by this code only; an unknown one is a newer version's.
            kind: EventKind::parse(&kind).unwrap_or(EventKind::Activate),
            chain_to: r.get(6)?,
            confidence: r.get(7)?,
        },
    ))
}

impl UserStore {
    /// Logs a match played with the deck as it is saved now.
    pub fn log_match(&self, entry: &MatchEntry) -> Result<MatchEntry, Error> {
        let deck_id = entry.deck_id.ok_or_else(|| Error::Data("scegli il deck della partita".into()))?;
        let deck = self.get(deck_id)?.ok_or_else(|| Error::Data(format!("il deck {deck_id} non esiste più")))?;
        let list = DeckList::of(&deck);
        self.insert_match(&MatchEntry { deck_name: deck.name, version: list.version(), ..entry.clone() }, Some(&list), &[])
    }

    /// Logs a match with what happened in it, in the order it happened
    /// (the recognition of the game window logs matches this way).
    pub fn log_match_with_events(&self, entry: &MatchEntry, events: &[MatchEvent]) -> Result<MatchEntry, Error> {
        check_events(events)?;
        let deck_id = entry.deck_id.ok_or_else(|| Error::Data("scegli il deck della partita".into()))?;
        let deck = self.get(deck_id)?.ok_or_else(|| Error::Data(format!("il deck {deck_id} non esiste più")))?;
        let list = DeckList::of(&deck);
        self.insert_match(&MatchEntry { deck_name: deck.name, version: list.version(), ..entry.clone() }, Some(&list), events)
    }

    /// The events of a match, in order.
    pub fn match_events(&self, match_id: i64) -> Result<Vec<MatchEvent>, Error> {
        Ok(self.events_where("match_id = ?1", match_id)?.into_values().next().unwrap_or_default())
    }

    /// The events of every match of a deck (or of every deck) that has some, by match id.
    pub fn match_events_by_deck(&self, deck_id: Option<i64>) -> Result<BTreeMap<i64, Vec<MatchEvent>>, Error> {
        self.events_where("match_id IN (SELECT id FROM matches WHERE ?1 IS NULL OR deck_id = ?1)", deck_id)
    }

    fn events_where(&self, filter: &str, arg: impl rusqlite::ToSql) -> Result<BTreeMap<i64, Vec<MatchEvent>>, Error> {
        let mut stmt = self.conn.prepare(&format!(
            "SELECT match_id, game, turn, side, card, kind, chain_to, confidence FROM match_events WHERE {filter} ORDER BY match_id, seq"
        ))?;
        let mut out = BTreeMap::<i64, Vec<MatchEvent>>::new();
        for row in stmt.query_map([arg], event_row)? {
            let (id, e) = row?;
            out.entry(id).or_default().push(e);
        }
        Ok(out)
    }

    /// Adds matches read from a CSV file to a deck. Matches without a
    /// version count as played with the deck as it is now.
    pub fn import_matches(&self, deck_id: i64, entries: &[MatchEntry]) -> Result<usize, Error> {
        let deck = self.get(deck_id)?.ok_or_else(|| Error::Data(format!("il deck {deck_id} non esiste più")))?;
        let list = DeckList::of(&deck);
        let current = list.version();
        for e in entries {
            let version = if e.version.trim().is_empty() { current.clone() } else { e.version.trim().to_owned() };
            let snapshot = (version == current).then_some(&list);
            self.insert_match(
                &MatchEntry { id: None, deck_id: Some(deck_id), deck_name: deck.name.clone(), version, ..e.clone() },
                snapshot,
                &[],
            )?;
        }
        Ok(entries.len())
    }

    fn insert_match(&self, entry: &MatchEntry, list: Option<&DeckList>, events: &[MatchEvent]) -> Result<MatchEntry, Error> {
        let e = normalized(entry)?;
        let snapshot = list.map(serde_json::to_string).transpose()?.unwrap_or_else(|| "{}".into());
        // The match and its events go in together or not at all.
        let tx = self.conn.unchecked_transaction()?;
        tx.execute(
            "INSERT INTO matches (deck_id, deck_name, deck_hash, deck_snapshot, played_at, opponent, first, games, result, tags, notes, source, opening_hand)
             VALUES (?1, ?2, ?3, ?4, COALESCE(NULLIF(?5, ''), strftime('%Y-%m-%d %H:%M', 'now', 'localtime')), ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13)",
            params![
                e.deck_id,
                e.deck_name,
                e.version,
                snapshot,
                e.played_at,
                e.opponent,
                e.first,
                e.games,
                e.result,
                serde_json::to_string(&e.tags)?,
                e.notes,
                e.source,
                serde_json::to_string(&e.opening_hand)?
            ],
        )?;
        let id = tx.last_insert_rowid();
        for (seq, ev) in events.iter().enumerate() {
            tx.execute(
                "INSERT INTO match_events (match_id, seq, game, turn, side, card, kind, chain_to, confidence) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9)",
                params![id, seq as i64, ev.game, ev.turn, ev.side.as_str(), ev.card, ev.kind.as_str(), ev.chain_to, ev.confidence],
            )?;
        }
        tx.commit()?;
        self.get_match(id)
    }

    /// Changes what was recorded about a match; the deck and its version stay.
    pub fn update_match(&self, entry: &MatchEntry) -> Result<MatchEntry, Error> {
        let id = entry.id.ok_or_else(|| Error::Data("partita senza id".into()))?;
        let e = normalized(entry)?;
        let changed = self.conn.execute(
            "UPDATE matches SET played_at = COALESCE(NULLIF(?2, ''), played_at), opponent = ?3, first = ?4, games = ?5, result = ?6, tags = ?7, notes = ?8 WHERE id = ?1",
            params![id, e.played_at, e.opponent, e.first, e.games, e.result, serde_json::to_string(&e.tags)?, e.notes],
        )?;
        if changed == 0 {
            return Err(Error::Data(format!("la partita {id} non esiste più")));
        }
        self.get_match(id)
    }

    fn get_match(&self, id: i64) -> Result<MatchEntry, Error> {
        Ok(self.conn.query_row(&format!("SELECT {COLUMNS} FROM matches WHERE id = ?"), [id], row)?)
    }

    pub fn delete_match(&self, id: i64) -> Result<(), Error> {
        let tx = self.conn.unchecked_transaction()?;
        tx.execute("DELETE FROM match_events WHERE match_id = ?", [id])?;
        tx.execute("DELETE FROM matches WHERE id = ?", [id])?;
        tx.commit()?;
        Ok(())
    }

    /// Matches of a deck, or of every deck, oldest first.
    pub fn matches(&self, deck_id: Option<i64>) -> Result<Vec<MatchEntry>, Error> {
        let mut stmt =
            self.conn.prepare(&format!("SELECT {COLUMNS} FROM matches WHERE ?1 IS NULL OR deck_id = ?1 ORDER BY played_at, id"))?;
        let rows = stmt.query_map([deck_id], row)?;
        Ok(rows.collect::<Result<_, _>>()?)
    }

    /// The versions a deck was played with, oldest first, with their lists
    /// (empty when unknown, e.g. imported from CSV).
    pub fn match_versions(&self, deck_id: i64) -> Result<Vec<(String, DeckList)>, Error> {
        let mut stmt = self.conn.prepare(
            // In the order of each version's first match, as the log lists
            // matches (by date, then by id for the same date).
            "SELECT deck_hash, MAX(CASE deck_snapshot WHEN '{}' THEN '' ELSE deck_snapshot END), MIN(played_at || printf('%020d', id)) AS first FROM matches WHERE deck_id = ? GROUP BY deck_hash ORDER BY first",
        )?;
        let rows =
            stmt.query_map([deck_id], |r| Ok((r.get::<_, String>(0)?, serde_json::from_str(&r.get::<_, String>(1)?).unwrap_or_default())))?;
        Ok(rows.collect::<Result<_, _>>()?)
    }

    /// Opponents and tags used so far, most frequent first, to suggest while logging.
    pub fn match_suggestions(&self) -> Result<(Vec<String>, Vec<String>), Error> {
        let mut stmt = self
            .conn
            .prepare("SELECT opponent FROM matches WHERE opponent != '' GROUP BY opponent ORDER BY COUNT(*) DESC, MAX(id) DESC")?;
        let opponents = stmt.query_map([], |r| r.get(0))?.collect::<Result<_, _>>()?;
        let mut counts = BTreeMap::<String, usize>::new();
        let mut stmt = self.conn.prepare("SELECT tags FROM matches")?;
        for tags in stmt.query_map([], |r| r.get::<_, String>(0))? {
            for t in serde_json::from_str::<Vec<String>>(&tags?).unwrap_or_default() {
                *counts.entry(t).or_default() += 1;
            }
        }
        let mut tags: Vec<(String, usize)> = counts.into_iter().collect();
        tags.sort_by(|a, b| b.1.cmp(&a.1).then(a.0.cmp(&b.0)));
        Ok((opponents, tags.into_iter().map(|(t, _)| t).collect()))
    }
}

const CSV_HEAD: [&str; 9] = ["data", "deck", "versione", "avversario", "turno", "game", "risultato", "tag", "note"];

fn csv_field(s: &str) -> String {
    if s.contains([',', ';', '"', '\n', '\r']) {
        format!("\"{}\"", s.replace('"', "\"\""))
    } else {
        s.to_owned()
    }
}

/// The log as CSV (comma separated, one match per line).
pub fn matches_to_csv(entries: &[MatchEntry]) -> String {
    let mut out = CSV_HEAD.join(",") + "\n";
    for e in entries {
        let turn = match e.first {
            Some(true) => "primo",
            Some(false) => "secondo",
            None => "",
        };
        let fields = [&e.played_at, &e.deck_name, &e.version, &e.opponent, turn, &e.games, &e.result, &e.tags.join(";"), &e.notes];
        out += &fields.map(csv_field).join(",");
        out.push('\n');
    }
    out
}

/// Splits CSV text into records, with quoted fields.
fn csv_records(text: &str, sep: char) -> Vec<Vec<String>> {
    let mut records = Vec::new();
    let (mut record, mut field, mut quoted) = (Vec::new(), String::new(), false);
    let mut chars = text.chars().peekable();
    while let Some(c) = chars.next() {
        match c {
            '"' if quoted && chars.peek() == Some(&'"') => {
                field.push('"');
                chars.next();
            }
            '"' => quoted = !quoted,
            c if c == sep && !quoted => record.push(std::mem::take(&mut field)),
            '\r' if !quoted => {}
            '\n' if !quoted => {
                record.push(std::mem::take(&mut field));
                records.push(std::mem::take(&mut record));
            }
            c => field.push(c),
        }
    }
    if !field.is_empty() || !record.is_empty() {
        record.push(field);
        records.push(record);
    }
    records.retain(|r| r.iter().any(|f| !f.trim().is_empty()));
    records
}

/// Reads matches from CSV written by DuelForge or by hand: columns are
/// found by name (Italian or English), separated by commas, semicolons or tabs.
pub fn matches_from_csv(text: &str) -> Result<Vec<MatchEntry>, Error> {
    let text = text.trim_start_matches('\u{feff}');
    let head = text.lines().next().unwrap_or_default();
    let sep = [';', '\t', ','].into_iter().max_by_key(|&s| head.matches(s).count()).unwrap_or(',');
    let mut records = csv_records(text, sep).into_iter();
    let head: Vec<String> =
        records.next().ok_or_else(|| Error::Data("il file CSV è vuoto".into()))?.iter().map(|h| h.trim().to_lowercase()).collect();
    let col = |names: &[&str]| head.iter().position(|h| names.contains(&h.as_str()));
    let date = col(&["data", "date", "played_at"]);
    let version = col(&["versione", "version"]);
    let opponent = col(&["avversario", "opponent", "matchup"]);
    let turn = col(&["turno", "turn", "first", "primo"]);
    let games = col(&["game", "games", "partite"]);
    let result = col(&["risultato", "result", "esito"]);
    let tags = col(&["tag", "tags"]);
    let notes = col(&["note", "notes"]);
    if games.is_none() && result.is_none() {
        return Err(Error::Data("nel CSV manca la colonna «risultato» o «game»".into()));
    }
    let mut out = Vec::new();
    for (line, r) in records.enumerate() {
        let get = |c: Option<usize>| c.and_then(|c| r.get(c)).map(|s| s.trim().to_owned()).unwrap_or_default();
        let first = match get(turn).to_lowercase().as_str() {
            "primo" | "first" | "1st" | "1" | "sì" | "si" | "yes" | "true" => Some(true),
            "secondo" | "second" | "2nd" | "2" | "no" | "false" => Some(false),
            _ => None,
        };
        let entry = MatchEntry {
            played_at: get(date),
            version: get(version),
            opponent: get(opponent),
            first,
            games: get(games),
            result: get(result),
            tags: get(tags).split([';', ',', '|']).map(|t| t.trim().to_owned()).filter(|t| !t.is_empty()).collect(),
            notes: get(notes),
            ..Default::default()
        };
        out.push(normalized(&entry).map_err(|e| Error::Data(format!("riga {}: {e}", line + 2)))?);
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn entry(deck_id: i64, opponent: &str, first: bool, games: &str) -> MatchEntry {
        MatchEntry { deck_id: Some(deck_id), opponent: opponent.into(), first: Some(first), games: games.into(), ..Default::default() }
    }

    #[test]
    fn versions_ignore_order_and_see_every_zone() {
        let a = DeckList { main: vec![1, 2, 2], extra: vec![9], side: vec![] };
        let b = DeckList { main: vec![2, 1, 2], extra: vec![9], side: vec![] };
        assert_eq!(a.version(), b.version());
        assert_eq!(a.version(), "06cb21a9", "the fingerprint never changes between builds");
        let moved = DeckList { main: vec![1, 2], extra: vec![9], side: vec![2] };
        assert_ne!(a.version(), moved.version(), "moving a card to the side is a new version");
        assert_eq!(
            a.changes(&moved),
            [CardChange { id: 2, zone: "main".into(), delta: -1 }, CardChange { id: 2, zone: "side".into(), delta: 1 }]
        );
    }

    #[test]
    fn results_from_games() {
        assert_eq!((match_result("WLW"), match_result("LL"), match_result("WL"), match_result("D")), ('W', 'L', 'D', 'D'));
        assert_eq!(parse_games("V S V").unwrap(), "WLW");
        assert_eq!(parse_games("w-l").unwrap(), "WL");
        assert!(parse_games("WLWW").is_err());
        assert!(parse_games("X").is_err());
    }

    #[test]
    fn log_versions_and_suggestions() {
        let store = UserStore::open_in_memory().unwrap();
        let deck = store.save(&Deck { name: "Invoked".into(), main: vec![1, 2, 2], ..Default::default() }).unwrap();
        let id = deck.id.unwrap();
        let m = store
            .log_match(&MatchEntry {
                played_at: "2026-10-01 20:00".into(),
                tags: vec!["ranked".into(), "Ranked".into()],
                ..entry(id, " Snake-Eye ", true, "W")
            })
            .unwrap();
        assert_eq!((m.deck_name.as_str(), m.result.as_str(), m.opponent.as_str()), ("Invoked", "W", "Snake-Eye"));
        assert_eq!(m.tags, ["ranked"]);
        let v1 = m.version.clone();

        store.save(&Deck { main: vec![1, 2, 3], ..deck }).unwrap();
        let m2 = store.log_match(&MatchEntry { played_at: "2026-10-02 20:00".into(), ..entry(id, "Tenpai", false, "LWL") }).unwrap();
        assert_eq!(m2.result, "L");
        assert_ne!(m2.version, v1);
        let now = store.log_match(&entry(id, "Snake-Eye", false, "WW")).unwrap();
        assert_eq!(now.played_at.len(), 16, "defaults to now: {}", now.played_at);
        assert!(store.log_match(&entry(id, "x", true, "")).is_err(), "a result is needed");
        assert!(store.log_match(&MatchEntry { deck_id: None, ..entry(id, "x", true, "W") }).is_err());

        let versions = store.match_versions(id).unwrap();
        assert_eq!(versions.iter().map(|v| v.0.as_str()).collect::<Vec<_>>(), [v1.as_str(), m2.version.as_str()]);
        assert_eq!(
            versions[0].1.changes(&versions[1].1),
            [CardChange { id: 2, zone: "main".into(), delta: -1 }, CardChange { id: 3, zone: "main".into(), delta: 1 }]
        );

        let (opponents, tags) = store.match_suggestions().unwrap();
        assert_eq!(
            (opponents.as_slice(), tags.as_slice()),
            (&["Snake-Eye".to_owned(), "Tenpai".to_owned()][..], &["ranked".to_owned()][..])
        );

        let edited =
            store.update_match(&MatchEntry { opponent: "Yubel".into(), games: "WLW".into(), result: String::new(), ..m2.clone() }).unwrap();
        assert_eq!((edited.opponent.as_str(), edited.result.as_str(), edited.version.as_str()), ("Yubel", "W", m2.version.as_str()));
        store.delete_match(m.id.unwrap()).unwrap();
        assert_eq!(store.matches(Some(id)).unwrap().len(), 2);
        assert_eq!(store.matches(None).unwrap().len(), 2);
        assert_eq!(store.matches(Some(999)).unwrap().len(), 0);
    }

    #[test]
    fn dates_take_one_form() {
        let d = |s: &str| canonical_date(s);
        assert_eq!(d("2026-10-01 20:00").as_deref(), Some("2026-10-01 20:00"));
        assert_eq!(d("2026-10-01T20:05:33").as_deref(), Some("2026-10-01 20:05"));
        assert_eq!(d("2026-10-01").as_deref(), Some("2026-10-01 00:00"));
        assert_eq!(d("1/2/2026").as_deref(), Some("2026-02-01 00:00"), "day first");
        assert_eq!(d("31.12.26 9:07").as_deref(), Some("2026-12-31 09:07"));
        assert_eq!(d("29/02/2024").as_deref(), Some("2024-02-29 00:00"));
        for bad in ["29/02/2026", "2026-13-01", "32/01/2026", "ieri", "2026-10-01 25:00", "1/2"] {
            assert_eq!(d(bad), None, "{bad}");
        }
        assert!(matches_from_csv("data;risultato\n31/12/2026;W\n").unwrap()[0].played_at == "2026-12-31 00:00");
        assert!(matches_from_csv("data;risultato\nieri;W\n").is_err(), "a date that cannot be read is an error");
    }

    #[test]
    fn dates_stored_as_typed_are_brought_to_one_form() {
        let store = UserStore::open_in_memory().unwrap();
        let deck = store.save(&Deck { name: "Invoked".into(), main: vec![1], ..Default::default() }).unwrap();
        let id = deck.id.unwrap();
        let m = store.log_match(&MatchEntry { played_at: "2026-10-02 20:00".into(), ..entry(id, "x", true, "W") }).unwrap();
        // As older versions kept them from a CSV.
        store.conn.execute("UPDATE matches SET played_at = '1/10/2026' WHERE id = ?", [m.id.unwrap()]).unwrap();
        crate::userdb::migrate(&store.conn).unwrap();
        assert_eq!(store.matches(Some(id)).unwrap()[0].played_at, "2026-10-01 00:00");
    }

    #[test]
    fn versions_are_in_the_order_of_their_first_match() {
        let store = UserStore::open_in_memory().unwrap();
        let deck = store.save(&Deck { name: "Invoked".into(), main: vec![9, 9], ..Default::default() }).unwrap();
        let id = deck.id.unwrap();
        let at = |s: &str| MatchEntry { played_at: s.into(), ..entry(id, "x", true, "W") };
        // Logged out of order: A on the 2nd, then B and A again on the 1st.
        let a = store.log_match(&at("2026-10-02 20:00")).unwrap().version;
        store.save(&Deck { main: vec![1, 9], ..deck.clone() }).unwrap();
        let b = store.log_match(&at("2026-10-01 20:00")).unwrap().version;
        store.save(&Deck { main: vec![9, 9], ..deck }).unwrap();
        store.log_match(&at("2026-10-01 20:00")).unwrap();
        // The log lists B's match first on the 1st (same time, lower id).
        assert_eq!(store.matches(Some(id)).unwrap()[0].version, b);
        let versions: Vec<String> = store.match_versions(id).unwrap().into_iter().map(|v| v.0).collect();
        assert_eq!(versions, [b, a]);
    }

    #[test]
    fn csv_round_trip() {
        let store = UserStore::open_in_memory().unwrap();
        let id = store.save(&Deck { name: "Invoked, \"Siracusa\"".into(), main: vec![1], ..Default::default() }).unwrap().id.unwrap();
        store
            .log_match(&MatchEntry {
                played_at: "2026-10-01 20:00".into(),
                notes: "brick; poi Ash".into(),
                tags: vec!["evento".into(), "bo3".into()],
                ..entry(id, "Snake-Eye", true, "WLW")
            })
            .unwrap();
        store.log_match(&MatchEntry { played_at: "2026-10-02 21:00".into(), first: None, ..entry(id, "", false, "L") }).unwrap();
        let csv = matches_to_csv(&store.matches(Some(id)).unwrap());
        assert!(
            csv.starts_with("data,deck,versione,avversario,turno,game,risultato,tag,note\n2026-10-01 20:00,\"Invoked, \"\"Siracusa\"\"\",")
        );
        let read = matches_from_csv(&csv).unwrap();
        assert_eq!(read.len(), 2);
        assert_eq!(
            (read[0].games.as_str(), read[0].result.as_str(), read[0].first, read[0].notes.as_str()),
            ("WLW", "W", Some(true), "brick; poi Ash")
        );
        assert_eq!(read[0].tags, ["evento", "bo3"]);
        assert_eq!((read[1].first, read[1].result.as_str()), (None, "L"));

        let other = store.save(&Deck { name: "Altro".into(), main: vec![5], ..Default::default() }).unwrap().id.unwrap();
        assert_eq!(store.import_matches(other, &read).unwrap(), 2);
        let imported = store.matches(Some(other)).unwrap();
        assert_eq!(imported[0].deck_name, "Altro");
        assert_eq!(imported[0].version, read[0].version, "the version in the file is kept");

        // A hand-made sheet: semicolons, Italian words, no version.
        let sheet = "Data;Avversario;Turno;Risultato\n2026-10-03;Yubel;secondo;vittoria\n\n2026-10-04;Tenpai;primo;S\n";
        let read = matches_from_csv(sheet).unwrap();
        assert_eq!(
            read.iter().map(|e| (e.opponent.as_str(), e.first, e.result.as_str(), e.games.as_str())).collect::<Vec<_>>(),
            [("Yubel", Some(false), "W", ""), ("Tenpai", Some(true), "L", "")]
        );
        store.import_matches(other, &read).unwrap();
        let versions = store.match_versions(other).unwrap();
        assert_eq!(versions.len(), 2);
        assert_eq!(versions[1].1.main, [5], "matches without a version get the current list");
        assert!(matches_from_csv("data;avversario\n2026-10-03;Yubel\n").is_err());
        assert!(matches_from_csv("risultato\nboh\n").unwrap_err().to_string().contains("riga 2"));
    }

    #[test]
    fn events_are_kept_in_order_and_go_with_their_match() {
        let store = UserStore::open_in_memory().unwrap();
        let id = store.save(&Deck { name: "Invoked".into(), main: vec![1, 2, 2], ..Default::default() }).unwrap().id.unwrap();
        let ev = |turn, side, card, kind, chain_to| MatchEvent { game: 1, turn, side, card, kind, chain_to, confidence: 0.9 };
        let events = [
            ev(1, Side::Me, 1, EventKind::Activate, None),
            ev(1, Side::Opp, 77, EventKind::Activate, Some(0)),
            ev(2, Side::Me, 2, EventKind::Draw, None),
        ];
        let m = store
            .log_match_with_events(
                &MatchEntry { source: "auto".into(), opening_hand: vec![1, 2, 2, 5, 6], ..entry(id, "Yubel", true, "L") },
                &events,
            )
            .unwrap();
        assert_eq!((m.source.as_str(), m.opening_hand.as_slice()), ("auto", &[1, 2, 2, 5, 6][..]));
        assert_eq!(store.match_events(m.id.unwrap()).unwrap(), events);
        let typed = store.log_match(&entry(id, "Tenpai", false, "W")).unwrap();
        assert_eq!((typed.source.as_str(), typed.opening_hand.len()), ("manual", 0));
        let by_match = store.match_events_by_deck(Some(id)).unwrap();
        assert_eq!(by_match.keys().copied().collect::<Vec<_>>(), [m.id.unwrap()], "matches without events are not listed");
        assert!(store.match_events_by_deck(Some(999)).unwrap().is_empty());

        // An edit keeps the events, the origin and the hand.
        let edited = store.update_match(&MatchEntry { opponent: "Branded".into(), ..m.clone() }).unwrap();
        assert_eq!((edited.source.as_str(), edited.opening_hand.len()), ("auto", 5));
        assert_eq!(store.match_events(m.id.unwrap()).unwrap().len(), 3);

        let bad = [ev(1, Side::Opp, 77, EventKind::Activate, Some(0))];
        assert!(store.log_match_with_events(&entry(id, "x", true, "W"), &bad).is_err(), "a chain needs an earlier event");
        assert!(store.log_match(&MatchEntry { source: "boh".into(), ..entry(id, "x", true, "W") }).is_err());
        assert_eq!(store.matches(Some(id)).unwrap().len(), 2, "a refused match leaves nothing behind");

        store.delete_match(m.id.unwrap()).unwrap();
        assert!(store.match_events(m.id.unwrap()).unwrap().is_empty());
    }

    #[test]
    fn logs_from_before_events_open_without_losses() {
        let dir = std::env::temp_dir().join(format!("duelforge-matchlog-{}", std::process::id()));
        let path = dir.join("user.db");
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        {
            // The match log as it was before events: no origin, no hand, no event table.
            let conn = rusqlite::Connection::open(&path).unwrap();
            conn.execute_batch(
                "CREATE TABLE matches (
                    id INTEGER PRIMARY KEY AUTOINCREMENT, deck_id INTEGER, deck_name TEXT NOT NULL, deck_hash TEXT NOT NULL,
                    deck_snapshot TEXT NOT NULL DEFAULT '{}', played_at TEXT NOT NULL, opponent TEXT NOT NULL DEFAULT '',
                    first INTEGER, games TEXT NOT NULL DEFAULT '', result TEXT NOT NULL, tags TEXT NOT NULL DEFAULT '[]',
                    notes TEXT NOT NULL DEFAULT '', created_at TEXT NOT NULL DEFAULT (datetime('now')));
                 INSERT INTO matches (deck_id, deck_name, deck_hash, played_at, opponent, first, games, result, tags, notes)
                 VALUES (1, 'Invoked', 'abcd1234', '2026-10-01 20:00', 'Yubel', 1, 'WLW', 'W', '[\"bo3\"]', 'nota');",
            )
            .unwrap();
        }
        let store = UserStore::open(&path).unwrap();
        let old = &store.matches(None).unwrap()[0];
        assert_eq!(
            (old.deck_name.as_str(), old.version.as_str(), old.opponent.as_str(), old.games.as_str(), old.notes.as_str()),
            ("Invoked", "abcd1234", "Yubel", "WLW", "nota")
        );
        assert_eq!(
            (old.first, old.tags.as_slice(), old.source.as_str(), old.opening_hand.len()),
            (Some(true), &["bo3".to_owned()][..], "manual", 0)
        );
        assert!(store.match_events(old.id.unwrap()).unwrap().is_empty());
        drop(store);
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
