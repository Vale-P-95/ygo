//! Per-card statistics of the match log, from what was seen in each match
//! (opening hand, draws, activations, summons, chains): how often a card is
//! seen, played or dead, how often the opponent answers it, which opponent
//! cards hurt, and three measures that hold up with few matches
//! (`docs/plans/partite-master-duel.md` §9):
//! - A1, impact in the opening hand: the opening hand is dealt at random, so
//!   win rate with the card against without it is a fair comparison, unlike
//!   "seen against not seen", which rewards cards of long games. Split by
//!   going first or second and pulled toward the deck's win rate;
//! - A2, win rate on a fixed mix: half first, half second, opponents as met in
//!   the last 30 days, each cell pulled toward its turn order's win rate;
//! - A5, hands without a starter, seen against the exact chance.
//!
//! No measure looks at a card's name: everything comes from the events.

use std::collections::{BTreeMap, BTreeSet};

use serde::{Deserialize, Serialize};

use crate::matches::{gamma, ln_choose, record, Record};
use crate::sim::{wilson, Rng};

/// Who did something in a match.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Side {
    Me,
    Opp,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum EventKind {
    Draw,
    Activate,
    Summon,
    Set,
}

/// One thing that happened in a match, in order.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CardEvent {
    pub turn: u32,
    pub side: Side,
    pub card: u32,
    pub kind: EventKind,
    /// Index of the event this one responds to in a chain.
    #[serde(default)]
    pub chain_to: Option<u32>,
}

/// One match, as the per-card statistics need it.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CardMatch {
    /// 'W', 'L' or 'D'.
    pub result: char,
    pub first: Option<bool>,
    #[serde(default)]
    pub opponent: String,
    /// "YYYY-MM-DD HH:MM".
    #[serde(default)]
    pub played_at: String,
    /// One id per copy; empty when not recorded.
    #[serde(default)]
    pub opening_hand: Vec<u32>,
    #[serde(default)]
    pub events: Vec<CardEvent>,
}

impl CardMatch {
    /// Something was recorded of what happened, not only the result.
    fn tracked(&self) -> bool {
        !self.events.is_empty() || !self.opening_hand.is_empty()
    }
}

/// Matches below which a per-card number is shown grey.
pub const MIN_MATCHES: u32 = 10;
/// A1: matches with and without the card a turn order needs.
pub const MIN_OPENING: u32 = 8;
/// A1: weight of the deck's win rate, in matches.
pub const OPENING_PRIOR: f64 = 10.0;
/// A2: weight of a turn order's win rate in each opponent's cell, in matches.
pub const MIX_PRIOR: f64 = 4.0;
/// A2: days of matches that make up the personal meta.
pub const MIX_DAYS: i64 = 30;
/// Draws from the posterior for the probabilities and the 80% intervals.
const SAMPLES: usize = 4000;

/// `count` out of `of`, with a 95% Wilson interval.
#[derive(Debug, Clone, Copy, Default, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Share {
    pub count: u32,
    pub of: u32,
    pub p: f64,
    pub lo: f64,
    pub hi: f64,
}

fn share(count: u32, of: u32) -> Share {
    let (lo, hi) = wilson(count as u64, of as u64);
    Share { count, of, p: if of == 0 { 0.0 } else { count as f64 / of as f64 }, lo, hi }
}

/// A difference of two win rates with its 95% interval (Newcombe's, from the two Wilson intervals).
#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Gap {
    pub d: f64,
    pub lo: f64,
    pub hi: f64,
}

fn gap(a: &Record, b: &Record) -> Option<Gap> {
    (a.decided() > 0 && b.decided() > 0).then(|| {
        let d = a.p - b.p;
        Gap { d, lo: d - (a.p - a.lo).hypot(b.hi - b.p), hi: d + (a.hi - a.p).hypot(b.p - b.lo) }
    })
}

/// How many times something happened, by id (a card, or a turn).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub struct Tally {
    pub id: u32,
    pub count: u32,
}

fn tallies(counts: BTreeMap<u32, u32>) -> Vec<Tally> {
    let mut out: Vec<Tally> = counts.into_iter().map(|(id, count)| Tally { id, count }).collect();
    out.sort_by(|a, b| b.count.cmp(&a.count).then(a.id.cmp(&b.id)));
    out
}

/// A1 within one turn order.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct OpeningStratum {
    pub first: bool,
    pub with: Record,
    pub without: Record,
    /// Win rates pulled toward the deck's in this turn order (posterior means).
    pub with_p: f64,
    pub without_p: f64,
    pub gap: f64,
    /// At least [`MIN_OPENING`] decided matches with and without.
    pub enough: bool,
}

/// A1: win rate with the card in the opening hand minus without it.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct OpeningImpact {
    pub strata: Vec<OpeningStratum>,
    /// Both turn orders together, weighted as Mantel-Haenszel weighs them.
    pub gap: f64,
    /// 80% credible interval.
    pub lo: f64,
    pub hi: f64,
    /// Probability that the card loses games by being in the opening hand.
    pub p_negative: f64,
    /// The two turn orders point opposite ways: show them apart, not the sum.
    pub opposite: bool,
    pub enough: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CardStats {
    pub card: u32,
    /// Copies in the deck (0 for a card seen but no longer in the list).
    pub copies: u32,
    /// Matches where the card was in the opening hand or drawn or used, of the tracked ones.
    pub seen: Share,
    /// Matches where it was activated or summoned.
    pub played: Share,
    /// Matches where it was in the opening hand, of those with one recorded.
    pub opening: Share,
    /// Matches where it was seen and never played, of those where it was seen.
    pub dead: Share,
    pub seen_record: Record,
    pub unseen_record: Record,
    /// Seen minus not seen: biased toward cards of long games, shown only next to A1.
    pub raw_gap: Option<Gap>,
    /// Activations and summons.
    pub uses: u32,
    /// Uses the opponent chained a response to, of all uses.
    pub interrupted: Share,
    /// Opponent cards that answered it.
    pub interrupted_by: Vec<Tally>,
    pub opening_impact: Option<OpeningImpact>,
    /// Seen and not seen in at least [`MIN_MATCHES`] decided matches each.
    pub enough: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct OpponentCard {
    pub card: u32,
    /// Matches where the opponent showed it, of the tracked ones.
    pub appears: Share,
    /// Your record when it appears: mostly "the opponent got to play", read with care.
    pub record: Record,
    /// Times it answered one of your cards in a chain.
    pub responses: u32,
    /// Your cards it answered.
    pub stopped: Vec<Tally>,
    /// Turns it answered in.
    pub turns: Vec<Tally>,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct MixCell {
    pub name: String,
    /// Weight in the mix: share of the matches of the last [`MIX_DAYS`] days.
    pub share: f64,
    pub matches: u32,
}

/// A2: win rate on half first, half second, against the personal meta.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Standardized {
    pub p: f64,
    /// 80% credible interval.
    pub lo: f64,
    pub hi: f64,
    /// Win rate of the same matches, as played.
    pub raw: f64,
    pub mix: Vec<MixCell>,
    /// 30 matches with the turn order known, 3 opponents with at least 5.
    pub enough: bool,
}

/// A5: opening hands without a starter, seen against expected.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Bricks {
    pub hands: u32,
    pub bricks: u32,
    pub observed: f64,
    /// Exact chance of a hand without starters, averaged over the hands' sizes.
    pub expected: f64,
    /// Two-sided exact binomial test: a small value more often means the
    /// hands were misread than bad luck.
    pub p_value: f64,
    pub enough: bool,
}

/// Average length of the tracked matches, in turns.
#[derive(Debug, Clone, Copy, Default, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Turns {
    pub wins: u32,
    pub wins_avg: f64,
    pub losses: u32,
    pub losses_avg: f64,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CardReport {
    pub matches: u32,
    /// Matches with events or an opening hand: the base of every per-card number.
    pub tracked: u32,
    pub with_hand: u32,
    pub cards: Vec<CardStats>,
    pub opponent_cards: Vec<OpponentCard>,
    pub standardized: Standardized,
    pub bricks: Option<Bricks>,
    pub turns: Turns,
}

/// Statistics of your cards (`main` and `extra` of the list, with copies,
/// plus any other card seen) and of the opponent's, over the matches in
/// chronological order. `starters` are the cards that count as starters for A5.
pub fn card_report(main: &[u32], extra: &[u32], starters: &[u32], matches: &[CardMatch]) -> CardReport {
    let tracked: Vec<&CardMatch> = matches.iter().filter(|m| m.tracked()).collect();
    let with_hand = tracked.iter().filter(|m| !m.opening_hand.is_empty()).count() as u32;

    // Your cards: the list in order, then any other card seen.
    let mut order: Vec<u32> = Vec::new();
    for &c in main.iter().chain(extra) {
        if !order.contains(&c) {
            order.push(c);
        }
    }
    let mut others = BTreeSet::new();
    for m in &tracked {
        for &c in m.opening_hand.iter().chain(m.events.iter().filter(|e| e.side == Side::Me).map(|e| &e.card)) {
            if !order.contains(&c) {
                others.insert(c);
            }
        }
    }
    order.extend(others);
    let copies = |c: u32| main.iter().chain(extra).filter(|&&x| x == c).count() as u32;
    let cards = order.iter().map(|&c| card_stats(c, copies(c), &tracked)).collect();

    CardReport {
        matches: matches.len() as u32,
        tracked: tracked.len() as u32,
        with_hand,
        cards,
        opponent_cards: opponent_cards(&tracked),
        standardized: standardized(matches),
        bricks: bricks(main, starters, &tracked),
        turns: turns(&tracked),
    }
}

/// Indices of your activations and summons, and whether the opponent answered each.
fn uses(m: &CardMatch) -> Vec<(usize, bool)> {
    m.events
        .iter()
        .enumerate()
        .filter(|(_, e)| e.side == Side::Me && matches!(e.kind, EventKind::Activate | EventKind::Summon))
        .map(|(i, _)| (i, m.events.iter().any(|r| r.side == Side::Opp && r.chain_to == Some(i as u32))))
        .collect()
}

fn card_stats(card: u32, copies: u32, tracked: &[&CardMatch]) -> CardStats {
    let mine = |m: &CardMatch| m.events.iter().filter(|e| e.side == Side::Me && e.card == card).count() > 0;
    let in_hand = |m: &CardMatch| m.opening_hand.contains(&card);
    let seen = |m: &CardMatch| in_hand(m) || mine(m);
    let played = |m: &CardMatch| {
        m.events.iter().any(|e| e.side == Side::Me && e.card == card && matches!(e.kind, EventKind::Activate | EventKind::Summon))
    };
    let n = tracked.len() as u32;
    let seen_n = tracked.iter().filter(|m| seen(m)).count() as u32;
    let played_n = tracked.iter().filter(|m| played(m)).count() as u32;
    let dead_n = tracked.iter().filter(|m| seen(m) && !played(m)).count() as u32;
    let hands: Vec<&&CardMatch> = tracked.iter().filter(|m| !m.opening_hand.is_empty()).collect();
    let opening_n = hands.iter().filter(|m| in_hand(m)).count() as u32;

    let seen_record = record(tracked.iter().filter(|m| seen(m)).map(|m| m.result));
    let unseen_record = record(tracked.iter().filter(|m| !seen(m)).map(|m| m.result));

    let (mut uses_n, mut interrupted_n) = (0, 0);
    let mut by = BTreeMap::<u32, u32>::new();
    for m in tracked {
        for (i, answered) in uses(m) {
            if m.events[i].card != card {
                continue;
            }
            uses_n += 1;
            if answered {
                interrupted_n += 1;
            }
            for r in m.events.iter().filter(|r| r.side == Side::Opp && r.chain_to == Some(i as u32)) {
                *by.entry(r.card).or_default() += 1;
            }
        }
    }

    CardStats {
        card,
        copies,
        seen: share(seen_n, n),
        played: share(played_n, n),
        opening: share(opening_n, hands.len() as u32),
        dead: share(dead_n, seen_n),
        enough: seen_record.decided() >= MIN_MATCHES && unseen_record.decided() >= MIN_MATCHES,
        raw_gap: gap(&seen_record, &unseen_record),
        seen_record,
        unseen_record,
        uses: uses_n,
        interrupted: share(interrupted_n, uses_n),
        interrupted_by: tallies(by),
        opening_impact: opening_impact(card, &hands),
    }
}

/// Samples of a Beta(a, b) posterior.
fn beta_samples(rng: &mut Rng, a: f64, b: f64) -> Vec<f64> {
    (0..SAMPLES)
        .map(|_| {
            let x = gamma(rng, a);
            x / (x + gamma(rng, b))
        })
        .collect()
}

fn quantile(sorted: &[f64], q: f64) -> f64 {
    sorted[((sorted.len() - 1) as f64 * q).round() as usize]
}

/// A1, from the matches with an opening hand and a known turn order.
fn opening_impact(card: u32, hands: &[&&CardMatch]) -> Option<OpeningImpact> {
    let mut rng = Rng::new(0x5eed ^ card as u64);
    let mut strata = Vec::new();
    // Mantel-Haenszel weight of each turn order, and its samples of the gap.
    let mut parts: Vec<(f64, Vec<f64>)> = Vec::new();
    for first in [true, false] {
        let layer: Vec<&&&CardMatch> = hands.iter().filter(|m| m.first == Some(first)).collect();
        let with = record(layer.iter().filter(|m| m.opening_hand.contains(&card)).map(|m| m.result));
        let without = record(layer.iter().filter(|m| !m.opening_hand.contains(&card)).map(|m| m.result));
        let deck = record(layer.iter().map(|m| m.result));
        if with.decided() == 0 || without.decided() == 0 {
            continue;
        }
        let (a0, b0) = (OPENING_PRIOR * deck.p, OPENING_PRIOR * (1.0 - deck.p));
        let post = |r: &Record| (a0 + r.wins as f64, b0 + r.losses as f64);
        let ((a1, b1), (a2, b2)) = (post(&with), post(&without));
        let (with_p, without_p) = (a1 / (a1 + b1), a2 / (a2 + b2));
        let s1 = beta_samples(&mut rng, a1, b1);
        let s2 = beta_samples(&mut rng, a2, b2);
        let (n1, n2) = (with.decided() as f64, without.decided() as f64);
        parts.push((n1 * n2 / (n1 + n2), s1.iter().zip(&s2).map(|(x, y)| x - y).collect()));
        strata.push(OpeningStratum {
            first,
            enough: with.decided() >= MIN_OPENING && without.decided() >= MIN_OPENING,
            with,
            without,
            with_p,
            without_p,
            gap: with_p - without_p,
        });
    }
    if strata.is_empty() {
        return None;
    }
    let total: f64 = parts.iter().map(|p| p.0).sum();
    let mut combined: Vec<f64> = (0..SAMPLES).map(|i| parts.iter().map(|(w, s)| w * s[i]).sum::<f64>() / total).collect();
    let gap = strata.iter().zip(&parts).map(|(s, (w, _))| w * s.gap).sum::<f64>() / total;
    let p_negative = combined.iter().filter(|&&d| d < 0.0).count() as f64 / SAMPLES as f64;
    combined.sort_by(f64::total_cmp);
    Some(OpeningImpact {
        opposite: strata.len() == 2 && strata[0].gap * strata[1].gap < 0.0,
        enough: strata.iter().all(|s| s.enough),
        gap,
        lo: quantile(&combined, 0.1),
        hi: quantile(&combined, 0.9),
        p_negative,
        strata,
    })
}

fn opponent_cards(tracked: &[&CardMatch]) -> Vec<OpponentCard> {
    #[derive(Default)]
    struct Acc {
        matches: u32,
        results: Vec<char>,
        responses: u32,
        stopped: BTreeMap<u32, u32>,
        turns: BTreeMap<u32, u32>,
    }
    let mut acc = BTreeMap::<u32, Acc>::new();
    for m in tracked {
        let shown: BTreeSet<u32> = m.events.iter().filter(|e| e.side == Side::Opp).map(|e| e.card).collect();
        for c in shown {
            let a = acc.entry(c).or_default();
            a.matches += 1;
            a.results.push(m.result);
        }
        for r in m.events.iter().filter(|e| e.side == Side::Opp) {
            let Some(target) = r.chain_to.and_then(|i| m.events.get(i as usize)) else { continue };
            if target.side == Side::Me {
                let a = acc.entry(r.card).or_default();
                a.responses += 1;
                *a.stopped.entry(target.card).or_default() += 1;
                *a.turns.entry(r.turn).or_default() += 1;
            }
        }
    }
    let n = tracked.len() as u32;
    let mut out: Vec<OpponentCard> = acc
        .into_iter()
        .map(|(card, a)| OpponentCard {
            card,
            appears: share(a.matches, n),
            record: record(a.results),
            responses: a.responses,
            stopped: tallies(a.stopped),
            turns: tallies(a.turns),
        })
        .collect();
    out.sort_by(|a, b| b.appears.count.cmp(&a.appears.count).then(b.responses.cmp(&a.responses)).then(a.card.cmp(&b.card)));
    out
}

/// Days since 1970-01-01 of "YYYY-MM-DD..." (Howard Hinnant's days_from_civil).
fn days(date: &str) -> Option<i64> {
    let mut parts = date.get(..10)?.split('-').map(|p| p.parse::<i64>().ok());
    let (y, m, d) = (parts.next()??, parts.next()??, parts.next()??);
    let y = if m <= 2 { y - 1 } else { y };
    let era = y.div_euclid(400);
    let yoe = y - era * 400;
    let doy = (153 * (m + if m > 2 { -3 } else { 9 }) + 2) / 5 + d - 1;
    Some(era * 146_097 + yoe * 365 + yoe / 4 - yoe / 100 + doy - 719_468)
}

fn opponent_name(m: &CardMatch) -> String {
    match m.opponent.trim() {
        // The unknown opponent is a group of its own (short games, early
        // concessions), not a match to drop.
        "" => "Sconosciuto".to_owned(),
        o => o.to_owned(),
    }
}

/// A2, from the matches with a known turn order.
fn standardized(matches: &[CardMatch]) -> Standardized {
    let known: Vec<&CardMatch> = matches.iter().filter(|m| m.first.is_some()).collect();
    let raw = record(known.iter().map(|m| m.result)).p;
    // The personal meta: opponents of the last MIX_DAYS days before the latest match.
    let last = known.iter().filter_map(|m| days(&m.played_at)).max();
    let recent: Vec<&&CardMatch> = known
        .iter()
        .filter(|m| match (last, days(&m.played_at)) {
            (Some(l), Some(d)) => l - d < MIX_DAYS,
            _ => true,
        })
        .collect();
    let mut weights = BTreeMap::<String, u32>::new();
    recent.iter().for_each(|m| *weights.entry(opponent_name(m)).or_default() += 1);
    let mut counts = BTreeMap::<String, u32>::new();
    known.iter().for_each(|m| *counts.entry(opponent_name(m)).or_default() += 1);

    let order = |first: bool| record(known.iter().filter(|m| m.first == Some(first)).map(|m| m.result));
    let (p_first, p_second) = (order(true).p, order(false).p);
    let mut rng = Rng::new(0xa2);
    let (mut p, mut samples) = (0.0, vec![0.0; SAMPLES]);
    let total = recent.len().max(1) as f64;
    let mut mix = Vec::new();
    for (name, w) in &weights {
        let share = *w as f64 / total;
        for (first, p_order) in [(true, p_first), (false, p_second)] {
            let cell = record(known.iter().filter(|m| m.first == Some(first) && opponent_name(m) == *name).map(|m| m.result));
            let (a, b) = (cell.wins as f64 + MIX_PRIOR * p_order, cell.losses as f64 + MIX_PRIOR * (1.0 - p_order));
            p += 0.5 * share * a / (a + b);
            for (s, x) in samples.iter_mut().zip(beta_samples(&mut rng, a.max(1e-3), b.max(1e-3))) {
                *s += 0.5 * share * x;
            }
        }
        mix.push(MixCell { name: name.clone(), share, matches: counts[name] });
    }
    mix.sort_by(|a, b| b.share.total_cmp(&a.share).then(a.name.cmp(&b.name)));
    samples.sort_by(f64::total_cmp);
    let (lo, hi) = if weights.is_empty() { (0.0, 1.0) } else { (quantile(&samples, 0.1), quantile(&samples, 0.9)) };
    Standardized { p, lo, hi, raw, enough: known.len() >= 30 && counts.values().filter(|&&c| c >= 5).count() >= 3, mix }
}

/// A5: needs starters in the list and opening hands.
fn bricks(main: &[u32], starters: &[u32], tracked: &[&CardMatch]) -> Option<Bricks> {
    let deck = main.len() as u32;
    let s = main.iter().filter(|c| starters.contains(c)).count() as u32;
    let hands: Vec<&Vec<u32>> = tracked.iter().map(|m| &m.opening_hand).filter(|h| !h.is_empty()).collect();
    if s == 0 || hands.is_empty() || deck == 0 {
        return None;
    }
    let none = |h: u32| if h > deck - s { 0.0 } else { (ln_choose(deck - s, h) - ln_choose(deck, h)).exp() };
    let expected = hands.iter().map(|h| none(h.len().min(deck as usize) as u32)).sum::<f64>() / hands.len() as f64;
    let bricks = hands.iter().filter(|h| !h.iter().any(|c| starters.contains(c))).count() as u32;
    let n = hands.len() as u32;
    let p_value = if expected <= 0.0 || expected >= 1.0 {
        // A sure outcome: either seen or impossible.
        let sure = if expected <= 0.0 { 0 } else { n };
        if bricks == sure {
            1.0
        } else {
            0.0
        }
    } else {
        let pmf = |k: u32| (ln_choose(n, k) + k as f64 * expected.ln() + (n - k) as f64 * (1.0 - expected).ln()).exp();
        let observed_p = pmf(bricks);
        (0..=n).map(pmf).filter(|&q| q <= observed_p * (1.0 + 1e-7)).sum::<f64>().min(1.0)
    };
    Some(Bricks { hands: n, bricks, observed: bricks as f64 / n as f64, expected, p_value, enough: n >= 30 })
}

fn turns(tracked: &[&CardMatch]) -> Turns {
    let mut t = Turns::default();
    let (mut w, mut l) = (0u32, 0u32);
    for m in tracked {
        let Some(last) = m.events.iter().map(|e| e.turn).max() else { continue };
        match m.result {
            'W' => (t.wins, w) = (t.wins + 1, w + last),
            'L' => (t.losses, l) = (t.losses + 1, l + last),
            _ => {}
        }
    }
    t.wins_avg = if t.wins == 0 { 0.0 } else { w as f64 / t.wins as f64 };
    t.losses_avg = if t.losses == 0 { 0.0 } else { l as f64 / t.losses as f64 };
    t
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ev(turn: u32, side: Side, card: u32, kind: EventKind, chain_to: Option<u32>) -> CardEvent {
        CardEvent { turn, side, card, kind, chain_to }
    }

    #[test]
    fn seen_played_dead_and_interrupted() {
        let m = |result, hand: Vec<u32>, events| CardMatch { result, first: Some(true), opening_hand: hand, events, ..Default::default() };
        let matches = [
            m('W', vec![1, 2], vec![ev(1, Side::Me, 1, EventKind::Activate, None), ev(1, Side::Opp, 9, EventKind::Activate, Some(0))]),
            m('L', vec![2, 3], vec![ev(1, Side::Me, 3, EventKind::Summon, None), ev(3, Side::Me, 1, EventKind::Draw, None)]),
            // Typed by hand: no events, no hand, left out of the per-card numbers.
            m('L', vec![], vec![]),
        ];
        let r = card_report(&[1, 1, 2, 3, 4], &[], &[], &matches);
        assert_eq!((r.matches, r.tracked, r.with_hand), (3, 2, 2));
        let c = |id: u32| r.cards.iter().find(|c| c.card == id).unwrap();
        assert_eq!((c(1).copies, c(1).seen.count, c(1).played.count, c(1).dead.count, c(1).opening.count), (2, 2, 1, 1, 1));
        assert_eq!((c(1).uses, c(1).interrupted.count, c(1).interrupted_by.as_slice()), (1, 1, &[Tally { id: 9, count: 1 }][..]));
        assert_eq!((c(2).seen.count, c(2).dead.count), (2, 2), "in hand and never played: dead twice");
        assert_eq!((c(4).seen.count, c(4).copies), (0, 1), "never seen");
        assert_eq!(r.cards.iter().map(|c| c.card).collect::<Vec<_>>(), [1, 2, 3, 4]);
        let x = &r.opponent_cards[0];
        assert_eq!(
            (x.card, x.appears.count, x.responses, x.stopped[0], x.turns[0]),
            (9, 1, 1, Tally { id: 1, count: 1 }, Tally { id: 1, count: 1 })
        );
        assert_eq!((r.turns.wins, r.turns.wins_avg, r.turns.losses, r.turns.losses_avg), (1, 1.0, 1, 3.0));
    }

    #[test]
    fn standardized_reweighs_turn_order_and_opponents() {
        // Many matches going first (easy) against A; few going second.
        let mut ms = Vec::new();
        let mut add = |opp: &str, first: bool, w: u32, l: u32| {
            for k in 0..w + l {
                ms.push(CardMatch {
                    result: if k < w { 'W' } else { 'L' },
                    first: Some(first),
                    opponent: opp.into(),
                    played_at: "2026-11-20 20:00".into(),
                    ..Default::default()
                });
            }
        };
        add("A", true, 16, 4);
        add("A", false, 2, 3);
        add("B", true, 3, 2);
        add("B", false, 1, 4);
        let s = standardized(&ms);
        assert!((s.raw - 22.0 / 35.0).abs() < 1e-9);
        // First: 19/25 = 0.76, second: 3/10 = 0.3. Cells pulled 4 matches toward them.
        let cell = |w: f64, l: f64, p: f64| (w + 4.0 * p) / (w + l + 4.0);
        let a = 0.5 * cell(16.0, 4.0, 0.76) + 0.5 * cell(2.0, 3.0, 0.3);
        let b = 0.5 * cell(3.0, 2.0, 0.76) + 0.5 * cell(1.0, 4.0, 0.3);
        let expected = 25.0 / 35.0 * a + 10.0 / 35.0 * b;
        assert!((s.p - expected).abs() < 1e-9, "{} {}", s.p, expected);
        assert!(s.p < s.raw, "going first less often lowers it");
        assert!(s.lo < s.p && s.p < s.hi);
        assert!(!s.enough, "two opponents only");
    }

    #[test]
    fn old_matches_leave_the_mix() {
        let m = |opp: &str, at: &str| CardMatch {
            result: 'W',
            first: Some(true),
            opponent: opp.into(),
            played_at: at.into(),
            ..Default::default()
        };
        let s = standardized(&[m("Old", "2026-09-01 10:00"), m("New", "2026-11-01 10:00"), m("", "2026-10-20 10:00")]);
        assert_eq!(s.mix.iter().map(|c| c.name.as_str()).collect::<Vec<_>>(), ["New", "Sconosciuto"]);
        assert_eq!(days("1970-01-01"), Some(0));
        assert_eq!(days("2026-03-01").unwrap() - days("2026-02-28").unwrap(), 1);
    }

    #[test]
    fn bricks_against_the_exact_chance() {
        // 4 starters in 8 cards, hands of 2: no starter with chance C(4,2)/C(8,2) = 6/28.
        let hand = |h: Vec<u32>| CardMatch { result: 'W', opening_hand: h, ..Default::default() };
        let ms: Vec<CardMatch> = (0..10).map(|k| hand(if k < 5 { vec![5, 6] } else { vec![1, 5] })).collect();
        let r = card_report(&[1, 2, 3, 4, 5, 6, 7, 8], &[], &[1, 2, 3, 4], &ms);
        let b = r.bricks.unwrap();
        assert_eq!((b.hands, b.bricks), (10, 5));
        assert!((b.expected - 6.0 / 28.0).abs() < 1e-12);
        assert!(b.p_value < 0.06, "{}", b.p_value);
        assert!(card_report(&[1, 2], &[], &[], &ms).bricks.is_none(), "no starters, no test");
    }

    /// The synthetic log of 40 matches (`tests/fixtures/partite/genera.py`):
    /// every number below is worked out by hand from how it was built.
    #[test]
    fn synthetic_log_gives_the_numbers_worked_out_by_hand() {
        #[derive(Deserialize)]
        struct Fixture {
            main: Vec<u32>,
            extra: Vec<u32>,
            starters: Vec<u32>,
            matches: Vec<CardMatch>,
        }
        let f: Fixture = serde_json::from_str(include_str!("../../../tests/fixtures/partite/sintetiche-40.json")).unwrap();
        let r = card_report(&f.main, &f.extra, &f.starters, &f.matches);
        let close = |a: f64, b: f64| (a - b).abs() < 1e-9;
        assert_eq!((r.matches, r.tracked, r.with_hand), (40, 40, 40));
        let c = |id: u32| r.cards.iter().find(|c| c.card == id).unwrap();

        // K wins more in the opening hand: going first (6+6)/(8+10) - (6+6)/(12+10),
        // going second (4+4)/18 - (4+4)/22; equal weights 8·12/20.
        let k = c(1002);
        let a1 = k.opening_impact.as_ref().unwrap();
        assert!(close(a1.strata[0].gap, 12.0 / 18.0 - 12.0 / 22.0) && close(a1.strata[1].gap, 8.0 / 18.0 - 8.0 / 22.0));
        assert!(close(a1.gap, 0.5 * (12.0 / 18.0 - 12.0 / 22.0) + 0.5 * (8.0 / 18.0 - 8.0 / 22.0)));
        assert!(a1.enough && !a1.opposite && a1.p_negative < 0.25 && a1.lo < a1.gap && a1.gap < a1.hi);
        assert_eq!((k.seen_record.wins, k.seen_record.losses, k.unseen_record.wins, k.unseen_record.losses), (10, 6, 10, 14));
        assert_eq!((k.uses, k.interrupted.count, k.interrupted_by.as_slice()), (16, 6, &[Tally { id: 4001, count: 6 }][..]));

        // N is neutral in the opening hand, but "seen" in every long game:
        // the raw gap says 5/25 - 15/15 = -0.8, A1 says 0.
        let n = c(1003);
        assert!(close(n.opening_impact.as_ref().unwrap().gap, 0.0));
        assert!(close(n.raw_gap.unwrap().d, -0.8));
        assert_eq!((n.seen.count, n.played.count, n.dead.count, n.opening.count), (25, 0, 25, 10));

        let s = c(1001);
        assert_eq!((s.seen.count, s.played.count, s.dead.count, s.copies), (8, 8, 0, 3));

        let x = r.opponent_cards.iter().find(|o| o.card == 4001).unwrap();
        assert_eq!((x.appears.count, x.record.wins, x.record.losses, x.responses), (6, 0, 6, 6));
        assert_eq!(x.turns, [Tally { id: 2, count: 4 }, Tally { id: 1, count: 2 }]);
        let y = r.opponent_cards.iter().find(|o| o.card == 4002).unwrap();
        assert_eq!((y.appears.count, y.record.wins, y.record.losses, y.responses), (20, 8, 12, 0));

        // Every opponent at its turn order's rate: half of 60% and half of 40%.
        assert!(close(r.standardized.p, 0.5) && close(r.standardized.raw, 0.5) && r.standardized.enough);
        assert_eq!(
            r.standardized.mix.iter().map(|m| (m.name.as_str(), m.matches)).collect::<Vec<_>>(),
            [("A", 10), ("B", 10), ("C", 10), ("D", 10)]
        );

        // 6 starters in 40 cards: no starter in 5 with chance C(34,5)/C(40,5); 16 hands of 40 had none.
        let b = r.bricks.unwrap();
        assert_eq!((b.hands, b.bricks), (40, 16));
        assert!(close(b.expected, 278_256.0 / 658_008.0) && b.p_value > 0.5);
        assert_eq!((r.turns.wins, r.turns.wins_avg, r.turns.losses, r.turns.losses_avg), (20, 3.0, 20, 5.0));
    }
}
