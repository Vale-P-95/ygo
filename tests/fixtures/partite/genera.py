"""Writes sintetiche-40.json: 40 matches with known effects, to check the
per-card statistics of the match log (ygo-stats card_impact.rs) by hand.

Cards (ids are made up, no Konami data):
- 1001 S, starter, 3 copies: no effect on the result.
- 1002 K, 3 copies: in the opening hand it wins more (by design, see below).
- 1003 N, 3 copies: no effect in the opening hand, but drawn late in every
  long game, and long games are lost: "seen vs not seen" calls it terrible,
  the opening-hand impact (A1) calls it neutral.
- 3001-3031: one copy each, filler.
- Opponent: 4001 X answers K in chain in the losses with K; 4002 Y is
  activated on turn 1 when the opponent goes first; 4003 ends every loss.

Going first, 20 matches, 12 W 8 L:
  K in hand: W1-6, L1-2 (6 W 2 L); without: 6 W 6 L.
  N in hand: W7-9, L3-4 (3 W 2 L, the stratum's 60%).
  S in hand: W7-8, L3-4.
Going second, 20 matches, 8 W 12 L:
  K in hand: W1-4, L1-4 (4 W 4 L); without: 4 W 8 L.
  N in hand: W5-6, L5-7 (2 W 3 L, the stratum's 40%).
  S in hand: W5-6, L5-6.
Opponents: A, B, C, D, each 3 W 2 L going first and 2 W 3 L going second.
Wins end on turn 3, losses on turn 5.

Run: python3 tests/fixtures/partite/genera.py
"""

import json
import pathlib

S, K, N = 1001, 1002, 1003
X, Y, END = 4001, 4002, 4003
FILLER = list(range(3001, 3032))
MAIN = [S] * 3 + [K] * 3 + [N] * 3 + FILLER

STRATA = {
    True: dict(wins=12, losses=8, k=("W1-6", "L1-2"), n=("W7-9", "L3-4"), s=("W7-8", "L3-4")),
    False: dict(wins=8, losses=12, k=("W1-4", "L1-4"), n=("W5-6", "L5-7"), s=("W5-6", "L5-6")),
}


def members(ranges):
    out = set()
    for r in ranges:
        kind, span = r[0], r[1:]
        lo, hi = (int(x) for x in span.split("-"))
        out |= {f"{kind}{i}" for i in range(lo, hi + 1)}
    return out


def opponent(label, first):
    # Groups of 3 W 2 L (first) or 2 W 3 L (second) per opponent.
    kind, i = label[0], int(label[1:]) - 1
    per = {(True, "W"): 3, (True, "L"): 2, (False, "W"): 2, (False, "L"): 3}[(first, kind)]
    return "ABCD"[i // per]


def event(turn, side, card, kind, chain_to=None):
    e = {"turn": turn, "side": side, "card": card, "kind": kind}
    if chain_to is not None:
        e["chainTo"] = chain_to
    return e


matches = []
for first in (True, False):
    st = STRATA[first]
    k, n, s = members(st["k"]), members(st["n"]), members(st["s"])
    labels = [f"W{i}" for i in range(1, st["wins"] + 1)] + [f"L{i}" for i in range(1, st["losses"] + 1)]
    for label in labels:
        idx = len(matches)
        won = label[0] == "W"
        hand = [c for c, group in ((K, k), (N, n), (S, s)) if label in group]
        fill = [FILLER[(idx * 5 + j) % len(FILLER)] for j in range(5 - len(hand))]
        hand += fill
        my_turn = 1 if first else 2
        events = []
        if not first:
            events.append(event(1, "opp", Y, "activate"))
        if K in hand:
            events.append(event(my_turn, "me", K, "activate"))
            if not won:
                events.append(event(my_turn, "opp", X, "activate", len(events) - 1))
        if S in hand:
            events.append(event(my_turn, "me", S, "summon"))
        if won:
            events.append(event(3, "me", fill[0], "set"))
        else:
            if N not in hand:
                events.append(event(5 if first else 4, "me", N, "draw"))
            events.append(event(5, "opp", END, "summon"))
        matches.append(
            {
                "playedAt": f"2026-11-{idx // 2 + 1:02d} {20 + idx % 2}:00",
                "opponent": opponent(label, first),
                "first": first,
                "games": "W" if won else "L",
                "result": "W" if won else "L",
                "source": "auto",
                "openingHand": hand,
                "events": events,
            }
        )

out = {
    "description": "40 partite sintetiche con effetti noti: vedi genera.py",
    "main": MAIN,
    "extra": [],
    "starters": [S, K],
    "matches": matches,
}
path = pathlib.Path(__file__).with_name("sintetiche-40.json")
path.write_text(json.dumps(out, indent=1) + "\n")
print(path, len(matches))
