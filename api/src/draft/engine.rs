//! The table itself: seats, packs, picks, passing and rounds. See the module docs one level
//! up for the rules; this file is their only implementation.

use serde::{Deserialize, Serialize};

use super::bot;
use super::build::{AutoBuild, auto_build};
use super::facts::FactsMap;

/// One card at the table, by **internal** card id — never on the wire (the handler dresses
/// it as a catalog card) — and whether it was dealt off a foil sheet.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct DraftCard {
    pub id: i32,
    pub foil: bool,
}

/// One seat's share of the table.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct SeatState {
    /// The pack in front of the seat right now (empty between rounds or once drained).
    pub pack: Vec<DraftCard>,
    /// The seat's packs for the rounds still to come, in round order.
    pub unopened: Vec<Vec<DraftCard>>,
    /// Everything the seat has taken, in pick order.
    pub picks: Vec<DraftCard>,
}

/// What the `draft_sessions.state` column stores: every seat and the step counter that
/// seeds the bots' tie-breaks. Versioned so a future shape can still read an old row.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct TableState {
    pub v: u32,
    pub seats: Vec<SeatState>,
    /// Steps (everyone-picks-then-pass rounds of the table) taken so far.
    pub step: u32,
    /// How many picks the user (seat 0) had when the current round's packs were opened.
    #[serde(default)]
    pub round_start: u32,
    /// Every seat's auto-built deck, frozen the moment the draft completes (one per seat, in
    /// seat order; empty while drafting). The build ranks cards by facts the daily sync
    /// rewrites (EDHREC rank, price), so recomputing it later could change a finished seat's
    /// deck — its colours, its basics — after the draft view showed it. Frozen, the view's
    /// summary, the save and the play table's draft seat are the same deck for good.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub builds: Vec<FrozenBuild>,
}

/// A seat's [`AutoBuild`] as stored: positions into the seat's `picks`, and its basics.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct FrozenBuild {
    /// Positions in the seat's `picks` of the spells the deck plays, ascending.
    pub main: Vec<u32>,
    /// Basic lands per colour, WUBRG order.
    pub basics: [u32; 5],
}

impl FrozenBuild {
    fn freeze(picks: &[DraftCard], build: &AutoBuild) -> Self {
        // `auto_build` keeps pick order in `main`, so one walk pairs each with its position.
        let mut main = Vec::with_capacity(build.main.len());
        let mut wanted = build.main.iter().peekable();
        for (at, card) in picks.iter().enumerate() {
            if wanted.peek() == Some(&card) {
                wanted.next();
                main.push(u32::try_from(at).unwrap_or(u32::MAX));
            }
        }
        Self {
            main,
            basics: build.basics,
        }
    }

    fn thaw(&self, picks: &[DraftCard]) -> AutoBuild {
        let mut in_main = vec![false; picks.len()];
        for at in &self.main {
            if let Some(slot) = in_main.get_mut(*at as usize) {
                *slot = true;
            }
        }
        let (main, sideboard): (Vec<_>, Vec<_>) =
            picks.iter().zip(in_main).partition(|(_, main)| *main);
        AutoBuild {
            colors: self
                .basics
                .iter()
                .enumerate()
                .filter(|(_, n)| **n > 0)
                .fold(0u8, |mask, (colour, _)| mask | (1 << colour)),
            main: main.into_iter().map(|(card, _)| *card).collect(),
            basics: self.basics,
            sideboard: sideboard.into_iter().map(|(card, _)| *card).collect(),
        }
    }
}

/// The current [`TableState::v`].
pub const STATE_VERSION: u32 = 1;

/// Why a pick was refused.
#[derive(Debug, PartialEq, Eq)]
pub enum PickError {
    /// The draft is over.
    Complete,
    /// No card at that index in the user's pack.
    BadIndex,
}

/// A draft in progress — the stored state plus the scalars the session row keeps in columns.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Table {
    pub seed: u32,
    /// Packs per player = rounds.
    pub rounds: u32,
    /// 1-based current round (stays at `rounds` once complete).
    pub round: u32,
    pub complete: bool,
    pub state: TableState,
}

/// Packs pass to the left (seat `i` → `i + 1`) in odd rounds and to the right in even ones.
pub fn passes_left(round: u32) -> bool {
    round % 2 == 1
}

impl Table {
    /// Seat a table of `players` and deal it `packs` — `players × rounds` of them in dealt
    /// order: pack `k` belongs to seat `k % players` for round `k / players + 1` (a short
    /// list leaves the last seats a round without a pack, which they simply sit out). Round
    /// one is opened and settled, so the user holds a card to pick unless the whole draft
    /// dealt nothing.
    pub fn deal(
        seed: u32,
        players: usize,
        rounds: u32,
        packs: Vec<Vec<DraftCard>>,
        facts: &FactsMap,
    ) -> Self {
        let players = players.max(1);
        let mut seats = vec![SeatState::default(); players];
        for seat in &mut seats {
            seat.unopened = vec![Vec::new(); rounds as usize];
        }
        for (k, pack) in packs.into_iter().enumerate() {
            let round = k / players;
            if let Some(slot) = seats[k % players].unopened.get_mut(round) {
                *slot = pack;
            }
        }
        let mut table = Self {
            seed,
            rounds: rounds.max(1),
            round: 0,
            complete: false,
            state: TableState {
                v: STATE_VERSION,
                seats,
                step: 0,
                round_start: 0,
                builds: Vec::new(),
            },
        };
        table.settle(facts);
        table
    }

    pub fn players(&self) -> usize {
        self.state.seats.len()
    }

    /// The user's next pick within the current round, 1-based.
    pub fn pick_in_round(&self) -> u32 {
        let taken = self
            .state
            .seats
            .first()
            .map_or(0, |s| u32::try_from(s.picks.len()).unwrap_or(u32::MAX));
        taken
            .saturating_sub(self.state.round_start)
            .saturating_add(1)
    }

    /// Whether every seat's build is frozen (true once complete, for any table this engine
    /// finished).
    pub fn builds_frozen(&self) -> bool {
        self.complete && self.state.builds.len() == self.state.seats.len()
    }

    /// Seat `seat`'s auto-built deck: the one frozen at completion, else (a table finished
    /// before builds were frozen) built now from `facts`. Empty for a seat the table lacks.
    pub fn seat_build(&self, seat: usize, facts: &FactsMap) -> AutoBuild {
        let Some(picks) = self.state.seats.get(seat).map(|s| s.picks.as_slice()) else {
            return AutoBuild::default();
        };
        match self.state.builds.get(seat).filter(|_| self.builds_frozen()) {
            Some(frozen) => frozen.thaw(picks),
            None => auto_build(picks, facts),
        }
    }

    /// The user's (seat 0's) current pack.
    pub fn user_pack(&self) -> &[DraftCard] {
        self.state.seats.first().map_or(&[], |s| s.pack.as_slice())
    }

    /// The user takes the card at `index` of their pack; every bot holding a pack takes its
    /// own pick; the packs pass; and the table settles until the user holds a card again or
    /// the draft is over.
    pub fn pick(&mut self, index: usize, facts: &FactsMap) -> Result<DraftCard, PickError> {
        if self.complete {
            return Err(PickError::Complete);
        }
        let Some(&card) = self.user_pack().get(index) else {
            return Err(PickError::BadIndex);
        };
        self.step(Some(index), facts);
        self.settle(facts);
        Ok(card)
    }

    /// Advance the table without the user: open the next round when every pack is drained
    /// (or finish after the last), and while the user's pack is empty but another seat's is
    /// not, let the bots pick and pass. Every bot-only step removes at least one card, so it
    /// terminates.
    pub fn settle(&mut self, facts: &FactsMap) {
        loop {
            if self.complete {
                return;
            }
            if self.state.seats.iter().all(|s| s.pack.is_empty()) {
                if self.round >= self.rounds {
                    self.complete = true;
                    // The facts in hand are every card at the table's (the handler loads them
                    // all for a pick or a deal), so this is the build the draft ended with.
                    self.state.builds = self
                        .state
                        .seats
                        .iter()
                        .map(|seat| {
                            FrozenBuild::freeze(&seat.picks, &auto_build(&seat.picks, facts))
                        })
                        .collect();
                    return;
                }
                self.round += 1;
                self.state.round_start = self
                    .state
                    .seats
                    .first()
                    .map_or(0, |s| u32::try_from(s.picks.len()).unwrap_or(u32::MAX));
                for seat in &mut self.state.seats {
                    seat.pack = if seat.unopened.is_empty() {
                        Vec::new()
                    } else {
                        seat.unopened.remove(0)
                    };
                }
                continue;
            }
            if !self.user_pack().is_empty() {
                return;
            }
            self.step(None, facts);
        }
    }

    /// One step: every seat with a card takes one, then every pack moves one seat.
    fn step(&mut self, user_index: Option<usize>, facts: &FactsMap) {
        let (seed, step) = (self.seed, self.state.step);
        for (seat_no, seat) in self.state.seats.iter_mut().enumerate() {
            if seat.pack.is_empty() {
                continue;
            }
            let at = if seat_no == 0 {
                user_index
            } else {
                bot::choose(&seat.pack, &seat.picks, facts, seed, step, seat_no)
            };
            if let Some(at) = at.filter(|at| *at < seat.pack.len()) {
                let card = seat.pack.remove(at);
                seat.picks.push(card);
            }
        }
        self.state.step = step.saturating_add(1);

        let n = self.players();
        let packs: Vec<Vec<DraftCard>> = self
            .state
            .seats
            .iter_mut()
            .map(|s| std::mem::take(&mut s.pack))
            .collect();
        let left = passes_left(self.round);
        for (from, pack) in packs.into_iter().enumerate() {
            let to = if left {
                (from + 1) % n
            } else {
                (from + n - 1) % n
            };
            self.state.seats[to].pack = pack;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::super::facts::{CardFacts, Rarity};
    use super::*;

    fn card(id: i32) -> DraftCard {
        DraftCard { id, foil: false }
    }

    /// `players × rounds` packs of `size` cards, ids `round*1000 + seat*100 + n`.
    fn packs(players: usize, rounds: u32, size: i32) -> Vec<Vec<DraftCard>> {
        let mut out = Vec::new();
        for round in 0..rounds as i32 {
            for seat in 0..players as i32 {
                out.push(
                    (0..size)
                        .map(|n| card(round * 1000 + seat * 100 + n))
                        .collect(),
                );
            }
        }
        out
    }

    fn facts_for(packs: &[Vec<DraftCard>]) -> FactsMap {
        packs
            .iter()
            .flatten()
            .map(|c| {
                (
                    c.id,
                    CardFacts {
                        colors: 1 << (c.id % 5),
                        rarity: if c.id % 7 == 0 {
                            Rarity::Rare
                        } else {
                            Rarity::Common
                        },
                        ..CardFacts::default()
                    },
                )
            })
            .collect()
    }

    fn total_cards(table: &Table) -> usize {
        table
            .state
            .seats
            .iter()
            .map(|s| s.pack.len() + s.picks.len() + s.unopened.iter().map(Vec::len).sum::<usize>())
            .sum()
    }

    #[test]
    fn dealing_opens_round_one_with_each_seats_own_pack() {
        let dealt = packs(3, 2, 4);
        let facts = facts_for(&dealt);
        let table = Table::deal(7, 3, 2, dealt.clone(), &facts);
        assert_eq!(table.round, 1);
        assert!(!table.complete);
        for seat in 0..3 {
            assert_eq!(table.state.seats[seat].pack, dealt[seat]);
            assert_eq!(
                table.state.seats[seat].unopened,
                vec![dealt[3 + seat].clone()]
            );
        }
    }

    #[test]
    fn packs_pass_left_in_odd_rounds_and_right_in_even_ones() {
        let dealt = packs(3, 2, 3);
        let facts = facts_for(&dealt);
        let mut table = Table::deal(1, 3, 2, dealt.clone(), &facts);
        assert_eq!(table.pick_in_round(), 1);
        table.pick(0, &facts).expect("pick");
        assert_eq!(table.pick_in_round(), 2);
        // Round one passes left: seat 0 now holds what seat 2 was dealt (minus its pick).
        assert!(table.user_pack().iter().all(|c| dealt[2].contains(c)));
        assert!(
            table.state.seats[1]
                .pack
                .iter()
                .all(|c| dealt[0].contains(c))
        );
        // Drain round one.
        table.pick(0, &facts).expect("pick");
        table.pick(0, &facts).expect("pick");
        assert_eq!(table.round, 2);
        assert_eq!(table.pick_in_round(), 1);
        assert_eq!(table.user_pack(), dealt[3].as_slice());
        table.pick(0, &facts).expect("pick");
        // Round two passes right: seat 0 holds what seat 1 opened.
        assert!(table.user_pack().iter().all(|c| dealt[4].contains(c)));
    }

    #[test]
    fn the_draft_completes_after_the_last_round_and_conserves_every_card() {
        let dealt = packs(4, 3, 5);
        let facts = facts_for(&dealt);
        let mut table = Table::deal(99, 4, 3, dealt, &facts);
        let total = total_cards(&table);
        let mut picks = 0;
        while !table.complete {
            table.pick(0, &facts).expect("pick");
            picks += 1;
            assert_eq!(total_cards(&table), total);
        }
        assert_eq!(picks, 15);
        assert!(table.state.seats.iter().all(|s| s.picks.len() == 15));
        assert_eq!(table.pick(0, &facts), Err(PickError::Complete));
    }

    #[test]
    fn a_bad_index_changes_nothing() {
        let dealt = packs(2, 1, 3);
        let facts = facts_for(&dealt);
        let mut table = Table::deal(5, 2, 1, dealt, &facts);
        let before = table.clone();
        assert_eq!(table.pick(3, &facts), Err(PickError::BadIndex));
        assert_eq!(table, before);
    }

    #[test]
    fn a_bot_only_ever_takes_from_the_pack_in_front_of_it() {
        let dealt = packs(4, 2, 4);
        let facts = facts_for(&dealt);
        let mut table = Table::deal(3, 4, 2, dealt, &facts);
        while !table.complete {
            let before: Vec<Vec<DraftCard>> =
                table.state.seats.iter().map(|s| s.pack.clone()).collect();
            let picked_before: Vec<usize> =
                table.state.seats.iter().map(|s| s.picks.len()).collect();
            let round = table.round;
            table.pick(0, &facts).expect("pick");
            if table.round != round {
                continue;
            }
            for seat in 1..4 {
                let new = &table.state.seats[seat].picks[picked_before[seat]..];
                assert_eq!(new.len(), 1);
                assert!(before[seat].contains(&new[0]), "seat {seat} took {new:?}");
            }
        }
    }

    #[test]
    fn unequal_packs_drain_and_the_user_never_waits_on_an_empty_pack() {
        // Seat 0 opens one card, seat 1 four, seat 2 none at all.
        let dealt = vec![
            vec![card(1)],
            vec![card(10), card(11), card(12), card(13)],
            vec![],
        ];
        let facts = facts_for(&dealt);
        let mut table = Table::deal(11, 3, 1, dealt, &facts);
        let mut picks = 0;
        while !table.complete {
            assert!(!table.user_pack().is_empty());
            table.pick(0, &facts).expect("pick");
            picks += 1;
        }
        let taken: usize = table.state.seats.iter().map(|s| s.picks.len()).sum();
        assert_eq!(taken, 5);
        assert!(picks >= 1);
    }

    #[test]
    fn the_same_seed_and_picks_replay_the_same_draft() {
        let dealt = packs(8, 3, 14);
        let facts = facts_for(&dealt);
        let run = |seed| {
            let mut table = Table::deal(seed, 8, 3, dealt.clone(), &facts);
            while !table.complete {
                let last = table.user_pack().len() - 1;
                table.pick(last, &facts).expect("pick");
            }
            table
        };
        assert_eq!(run(123), run(123));
        assert_eq!(run(123).state.seats[0].picks.len(), 42);
    }

    #[test]
    fn the_builds_freeze_at_completion_and_ignore_later_facts() {
        let dealt = packs(3, 2, 6);
        let facts = facts_for(&dealt);
        let mut table = Table::deal(17, 3, 2, dealt.clone(), &facts);
        assert!(
            table.state.builds.is_empty(),
            "nothing frozen while drafting"
        );
        while !table.complete {
            table.pick(0, &facts).expect("pick");
        }
        assert!(table.builds_frozen());
        // What the draft ended with, read back with the facts it was built from…
        let built: Vec<AutoBuild> = (0..3)
            .map(|seat| auto_build(&table.state.seats[seat].picks, &facts))
            .collect();
        // …is what every later read answers, whatever the catalog says by then: a sync that
        // reprices or re-ranks every card (here: every card turned another colour and rarity)
        // or no facts at all.
        let drifted: FactsMap = facts
            .iter()
            .map(|(id, f)| {
                (
                    *id,
                    CardFacts {
                        colors: f.colors.rotate_left(1) & 0b11111,
                        rarity: Rarity::Mythic,
                        edhrec_rank: Some(1),
                        price_cents: Some(10_000),
                        ..f.clone()
                    },
                )
            })
            .collect();
        for (seat, build) in built.iter().enumerate() {
            assert_eq!(&table.seat_build(seat, &drifted), build, "seat {seat}");
            assert_eq!(
                &table.seat_build(seat, &FactsMap::new()),
                build,
                "seat {seat}"
            );
        }
        assert_ne!(
            (0..3)
                .map(|seat| auto_build(&table.state.seats[seat].picks, &drifted))
                .collect::<Vec<_>>(),
            built,
            "the drift must change a fresh build, or this proves nothing"
        );
        // And the frozen builds survive the state column's round trip.
        let json = serde_json::to_string(&table.state).expect("encode");
        let state: TableState = serde_json::from_str(&json).expect("decode");
        assert_eq!(state, table.state);
        // A row written before builds were frozen still reads (and builds from facts).
        let mut legacy = table.clone();
        legacy.state.builds.clear();
        assert!(!legacy.builds_frozen());
        assert_eq!(legacy.seat_build(1, &facts), built[1]);
        assert_eq!(table.seat_build(9, &facts), AutoBuild::default());
    }

    #[test]
    fn a_draft_that_dealt_nothing_is_complete_at_once() {
        let table = Table::deal(1, 2, 2, Vec::new(), &FactsMap::new());
        assert!(table.complete);
    }
}
