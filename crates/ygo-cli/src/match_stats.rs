//! `match-stats`: the per-card statistics of the match log
//! (`ygo_stats::card_impact`), from the app's `user.db` or from a JSON file
//! like `tests/fixtures/partite/sintetiche-40.json`, to check the numbers
//! without the app.

use std::collections::HashMap;
use std::path::Path;

use anyhow::{bail, Context, Result};
use serde::Deserialize;
use ygo_data::matchlog::{self, EventKind, MatchEntry, MatchEvent, Side};
use ygo_data::{CardStore, UserStore};
use ygo_stats::card_impact::{self, CardEvent, CardMatch, CardReport};

/// A logged match with its events, as the stats read it.
pub fn card_match(entry: &MatchEntry, events: &[MatchEvent]) -> CardMatch {
    let result = entry.result.chars().next().unwrap_or_else(|| matchlog::match_result(&entry.games));
    CardMatch {
        result,
        first: entry.first,
        opponent: entry.opponent.clone(),
        played_at: entry.played_at.clone(),
        opening_hand: entry.opening_hand.clone(),
        events: events
            .iter()
            .map(|e| CardEvent {
                turn: e.turn,
                side: match e.side {
                    Side::Me => card_impact::Side::Me,
                    Side::Opp => card_impact::Side::Opp,
                },
                card: e.card,
                kind: match e.kind {
                    EventKind::Draw => card_impact::EventKind::Draw,
                    EventKind::Activate => card_impact::EventKind::Activate,
                    EventKind::Summon => card_impact::EventKind::Summon,
                    EventKind::Set => card_impact::EventKind::Set,
                },
                chain_to: e.chain_to,
            })
            .collect(),
    }
}

#[derive(Deserialize)]
struct FileMatch {
    #[serde(flatten)]
    entry: MatchEntry,
    #[serde(default)]
    events: Vec<MatchEvent>,
}

#[derive(Deserialize)]
struct File {
    main: Vec<u32>,
    #[serde(default)]
    extra: Vec<u32>,
    #[serde(default)]
    starters: Vec<u32>,
    matches: Vec<FileMatch>,
}

pub fn run(dir: &Path, file: Option<&Path>, deck: Option<i64>, user_db: Option<&Path>, json: bool) -> Result<()> {
    let report = match (file, deck) {
        (Some(path), _) => {
            let text = std::fs::read_to_string(path).with_context(|| format!("cannot read {}", path.display()))?;
            let f: File = serde_json::from_str(&text).with_context(|| format!("cannot parse {}", path.display()))?;
            let matches: Vec<CardMatch> = f.matches.iter().map(|m| card_match(&m.entry, &m.events)).collect();
            card_impact::card_report(&f.main, &f.extra, &f.starters, &matches)
        }
        (None, Some(id)) => {
            let default = dir.join("user.db");
            let path = user_db.unwrap_or(&default);
            if !path.exists() {
                bail!("{} not found: pass --user-db with the app's user.db", path.display());
            }
            let store = UserStore::open(path)?;
            let deck = store.get(id)?.with_context(|| format!("no deck {id} in {}", path.display()))?;
            let events = store.match_events_by_deck(Some(id))?;
            let matches: Vec<CardMatch> = store
                .matches(Some(id))?
                .iter()
                .map(|m| card_match(m, m.id.and_then(|i| events.get(&i)).map_or(&[][..], |e| e.as_slice())))
                .collect();
            let starters = deck.roles.get(ygo_stats::roles::STARTER).cloned().unwrap_or_default();
            card_impact::card_report(&deck.main, &deck.extra, &starters, &matches)
        }
        (None, None) => bail!("pass --file <json> or --deck <id>"),
    };
    if json {
        println!("{}", serde_json::to_string_pretty(&report)?);
    } else {
        print_report(&report, &names(dir, &report));
    }
    Ok(())
}

/// Card names from `cards.db`, when there is one.
fn names(dir: &Path, r: &CardReport) -> HashMap<u32, String> {
    let ids: Vec<u32> = r.cards.iter().map(|c| c.card).chain(r.opponent_cards.iter().map(|c| c.card)).collect();
    CardStore::open(&dir.join("cards.db"))
        .and_then(|s| s.get_many(&ids))
        .map(|cards| cards.into_iter().map(|c| (c.id, c.name)).collect())
        .unwrap_or_default()
}

fn pct(p: f64) -> String {
    format!("{:.1}%", 100.0 * p)
}

fn print_report(r: &CardReport, names: &HashMap<u32, String>) {
    let name = |id: u32| names.get(&id).cloned().unwrap_or_else(|| id.to_string());
    println!("matches {}, with events or hand {}, with opening hand {}", r.matches, r.tracked, r.with_hand);
    let s = &r.standardized;
    println!(
        "A2 standardized win rate {} (80% {}-{}), as played {}{}",
        pct(s.p),
        pct(s.lo),
        pct(s.hi),
        pct(s.raw),
        if s.enough { "" } else { "  [few matches]" }
    );
    if let Some(b) = &r.bricks {
        println!(
            "A5 hands without a starter {}/{} = {}, expected {}, p = {:.3}{}",
            b.bricks,
            b.hands,
            pct(b.observed),
            pct(b.expected),
            b.p_value,
            if b.enough { "" } else { "  [few matches]" }
        );
    }
    println!("turns: wins {:.2} ({}), losses {:.2} ({})", r.turns.wins_avg, r.turns.wins, r.turns.losses_avg, r.turns.losses);
    println!();
    println!("card\tcopies\tseen\tplayed\tdead\topening\tA1 gap (80%)\tP(<0)\tfirst/second\traw seen-unseen\tinterrupted");
    for c in &r.cards {
        let a1 = c.opening_impact.as_ref().map_or("-\t-\t-".to_owned(), |a| {
            let strata: Vec<String> = a.strata.iter().map(|s| format!("{}{:+.3}", if s.first { "1st" } else { "2nd" }, s.gap)).collect();
            format!(
                "{:+.3} ({:+.3}..{:+.3}){}{}\t{:.2}\t{}",
                a.gap,
                a.lo,
                a.hi,
                if a.enough { "" } else { " [few]" },
                if a.opposite { " [opposite]" } else { "" },
                a.p_negative,
                strata.join(" ")
            )
        });
        let raw = c.raw_gap.map_or("-".to_owned(), |g| format!("{:+.3}", g.d));
        println!(
            "{}\t{}\t{}/{}\t{}\t{}\t{}\t{a1}\t{raw}\t{}/{}",
            name(c.card),
            c.copies,
            c.seen.count,
            c.seen.of,
            c.played.count,
            c.dead.count,
            c.opening.count,
            c.interrupted.count,
            c.uses
        );
    }
    println!();
    println!("opponent card\tmatches\tyour record\tresponses\tstopped\tturns");
    for o in &r.opponent_cards {
        let tally = |t: &[ygo_stats::card_impact::Tally], f: &dyn Fn(u32) -> String| {
            t.iter().map(|t| format!("{}×{}", f(t.id), t.count)).collect::<Vec<_>>().join(", ")
        };
        println!(
            "{}\t{}\t{}-{}\t{}\t{}\t{}",
            name(o.card),
            o.appears.count,
            o.record.wins,
            o.record.losses,
            o.responses,
            tally(&o.stopped, &name),
            tally(&o.turns, &|t| format!("T{t}"))
        );
    }
}
