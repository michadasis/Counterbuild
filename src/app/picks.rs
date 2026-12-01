//! Learns which augments you take in ARAM Mayhem from the card you click,
//! or failing that the card last under the cursor: the game doesn't report
//! them.

use std::time::{Duration, SystemTime};

/// An augment you took, and the cards it was chosen from.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Picked {
    /// Empty when the cursor wasn't over a card before the cards went away.
    pub name: String,
    pub offer: Vec<String>,
}

/// How far from a title's center the cursor can be and still be on its card,
/// as a fraction of the width read for the titles: at 1080p the cards are
/// 317 px wide and 50 px apart, in a strip 1459 px wide.
const CARD_HALF_WIDTH: f64 = 0.105;
/// The cards reach from y 194 to their reroll buttons at y 781, and the
/// strip read for the titles from y 302 to 582 (its height is 1).
const CARD_TOP: f64 = -0.4;
const CARD_BOTTOM: f64 = 1.75;
/// Reads in a row without the cards before they count as gone. One can miss
/// them while a card turns over after a reroll.
const GONE_READS: u32 = 2;

#[derive(Debug, Default)]
pub(crate) struct PickTracker {
    /// The cards on screen, left to right, with the center of each title.
    cards: Vec<(String, f64)>,
    /// The center of the card last under the cursor. A rerolled card takes
    /// the place of the old one.
    hover: Option<f64>,
    /// The center of the card last clicked, unless that click rerolled it.
    clicked: Option<f64>,
    /// Reads since the cards were last seen.
    gone: u32,
    game: Option<SystemTime>,
    pub picks: Vec<Picked>,
}

impl PickTracker {
    /// Starts over when this is another game than the last one (a game's
    /// start time stays the same through a reconnect), and says so.
    pub fn game(&mut self, start: SystemTime) -> bool {
        let same = self.game.is_some_and(|g| {
            let d = g.duration_since(start).unwrap_or_else(|e| e.duration());
            d < Duration::from_secs(60)
        });
        if !same {
            *self = PickTracker {
                game: Some(start),
                ..Default::default()
            };
        }
        !same
    }

    /// Your augments as the scoreboard shows them, each as the names its icon
    /// can be. A pick whose offer had exactly one of those names takes it, so
    /// a wrong guess from the cursor is fixed and look-alikes are told apart;
    /// an augment that matches no pick is added when its icon is its own.
    pub fn confirm(&mut self, shown: &[Vec<String>]) {
        for names in shown {
            if self.picks.iter().any(|p| names.contains(&p.name)) {
                continue;
            }
            let fix = self.picks.iter().position(|p| {
                p.offer.iter().filter(|o| names.contains(o)).count() == 1
                    && !shown.iter().any(|s| s.contains(&p.name))
            });
            match (fix, names.as_slice()) {
                (Some(i), _) => {
                    let p = &mut self.picks[i];
                    p.name = p.offer.iter().find(|o| names.contains(o)).unwrap().clone();
                }
                (None, [n]) => self.picks.push(Picked {
                    name: n.clone(),
                    offer: vec![n.clone()],
                }),
                (None, _) => {}
            }
        }
    }

    /// A read that found these cards. A card it didn't read keeps its last
    /// name.
    pub fn seen(&mut self, mut cards: Vec<(String, f64)>) {
        let kept = cards
            .iter()
            .filter(|c| self.cards.iter().any(|o| o.0 == c.0))
            .count();
        if !self.cards.is_empty() && kept + 1 < cards.len().min(self.cards.len()) {
            // A new choice before the last one was seen to go away.
            self.finish();
        }
        if kept < cards.len() {
            // A card was rerolled, so the last click was its reroll button.
            self.clicked = None;
        }
        for o in &self.cards {
            if !cards.iter().any(|c| (c.1 - o.1).abs() < CARD_HALF_WIDTH) {
                cards.push(o.clone());
            }
        }
        cards.sort_by(|a, b| a.1.total_cmp(&b.1));
        self.cards = cards;
        self.gone = 0;
    }

    /// A read that found no cards on screen.
    pub fn missed(&mut self) -> Option<&Picked> {
        if self.cards.is_empty() {
            return None;
        }
        self.gone += 1;
        if self.gone < GONE_READS {
            return None;
        }
        self.finish();
        self.picks.last()
    }

    fn finish(&mut self) {
        let offer: Vec<String> = self.cards.iter().map(|c| c.0.clone()).collect();
        let name = self
            .clicked
            .or(self.hover)
            .and_then(|x| self.card_at(x))
            .map(|i| offer[i].clone())
            .unwrap_or_default();
        self.picks.push(Picked { name, offer });
        self.cards.clear();
        self.hover = None;
        self.clicked = None;
        self.gone = 0;
    }

    /// The cursor, as fractions of the strip read for the card titles, and
    /// whether the button is down. Only counts while the last read saw the
    /// cards; after a card is clicked the cursor goes elsewhere.
    pub fn pointer(&mut self, x: f64, y: f64, down: bool) {
        if self.cards.is_empty() || self.gone > 0 || !(CARD_TOP..=CARD_BOTTOM).contains(&y) {
            return;
        }
        if let Some(i) = self.card_at(x) {
            self.hover = Some(self.cards[i].1);
            if down {
                self.clicked = self.hover;
            }
        }
    }

    /// Whether augment cards are on screen.
    pub fn choosing(&self) -> bool {
        !self.cards.is_empty() && self.gone == 0
    }

    fn card_at(&self, x: f64) -> Option<usize> {
        self.cards
            .iter()
            .enumerate()
            .map(|(i, c)| (i, (c.1 - x).abs()))
            .filter(|c| c.1 < CARD_HALF_WIDTH)
            .min_by(|a, b| a.1.total_cmp(&b.1))
            .map(|c| c.0)
    }

    /// Corrects pick i: name is one of its cards, or None to drop it.
    pub fn set(&mut self, i: usize, name: Option<&str>) {
        if i >= self.picks.len() {
            return;
        }
        match name {
            Some(n) => self.picks[i].name = n.into(),
            None => {
                self.picks.remove(i);
            }
        }
    }

    /// The names of the augments taken this game.
    pub fn names(&self) -> Vec<String> {
        self.picks
            .iter()
            .filter(|p| !p.name.is_empty())
            .map(|p| p.name.clone())
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn names(t: &PickTracker) -> Vec<&str> {
        t.picks.iter().map(|p| p.name.as_str()).collect()
    }

    fn offer(names: &[&str]) -> Vec<(String, f64)> {
        names
            .iter()
            .enumerate()
            .map(|(i, n)| (n.to_string(), 0.25 + 0.25 * i as f64))
            .collect()
    }

    #[test]
    fn picks_the_last_hovered_card() {
        let mut t = PickTracker::default();
        t.game(SystemTime::UNIX_EPOCH);
        t.seen(offer(&["Goliath", "Eureka", "Typhoon"]));
        t.pointer(0.26, 0.4, false);
        t.pointer(0.74, 1.6, false); // the third card's reroll button
        t.seen(offer(&["Goliath", "Eureka", "Jeweled Gauntlet"]));
        t.pointer(0.52, 0.3, false);
        assert!(t.missed().is_none(), "one read without the cards");
        t.pointer(0.25, 0.3, false); // moving away after the click
        let p = t.missed().cloned().unwrap();
        assert_eq!(p.name, "Eureka");
        assert_eq!(p.offer, ["Goliath", "Eureka", "Jeweled Gauntlet"]);
        assert!(t.missed().is_none());
        assert_eq!(names(&t), ["Eureka"]);
    }

    /// Pinball over Magic Missile, and Get Excited! over Upgrade
    /// Stormsurge, were saved as the card left of the one taken: the cursor
    /// crossed it in the second before the next read saw the cards gone.
    #[test]
    fn picks_the_clicked_card() {
        let mut t = PickTracker::default();
        t.seen(offer(&["Pinball", "Magic Missile", "Sap Magic"]));
        t.pointer(0.5, 0.5, false);
        t.pointer(0.5, 0.5, true);
        t.pointer(0.25, 0.5, false); // on the way out, before the next read
        t.missed();
        assert_eq!(t.missed().unwrap().name, "Magic Missile");
        // A click that rerolls a card doesn't take it.
        t.seen(offer(&["Pinball", "Magic Missile", "Sap Magic"]));
        t.pointer(0.75, 1.6, true);
        t.seen(offer(&["Pinball", "Magic Missile", "Twin Fire"]));
        t.pointer(0.25, 0.5, false);
        t.missed();
        assert_eq!(t.missed().unwrap().name, "Pinball");
    }

    #[test]
    fn rerolls_and_misses_are_not_picks() {
        let mut t = PickTracker::default();
        t.seen(offer(&["Goliath", "Eureka", "Typhoon"]));
        t.pointer(0.75, 1.6, false);
        t.missed(); // the card turning over
        t.seen(offer(&["Goliath", "Eureka", "Jeweled Gauntlet"]));
        // A read that missed a card keeps it.
        t.seen(offer(&["Goliath", "Eureka"]));
        t.missed();
        assert_eq!(t.missed().unwrap().name, "Jeweled Gauntlet");
        // Between the cards, or below the reroll buttons on the tooltip: no hover.
        let mut t2 = PickTracker::default();
        t2.seen(offer(&["Goliath", "Eureka", "Typhoon"]));
        for (x, y) in [(0.375, 0.5), (0.5, 1.95), (0.95, 0.5)] {
            t2.pointer(x, y, false);
        }
        t2.missed();
        assert_eq!(t2.missed().unwrap().name, "", "no card was hovered");
    }

    #[test]
    fn new_game_and_corrections() {
        let mut t = PickTracker::default();
        let start = SystemTime::UNIX_EPOCH + Duration::from_secs(1000);
        t.game(start);
        t.seen(offer(&["Goliath", "Eureka", "Typhoon"]));
        t.pointer(0.25, 0.5, false);
        t.missed();
        t.missed();
        // A new offer straight after another counts the first one as taken.
        t.seen(offer(&["Goliath", "Eureka", "Typhoon"]));
        t.pointer(0.5, 0.5, false);
        t.seen(offer(&["Tank Engine", "ADAPt", "Firebrand"]));
        assert_eq!(names(&t), ["Goliath", "Eureka"]);
        t.set(1, Some("Typhoon"));
        t.set(0, None);
        assert_eq!(names(&t), ["Typhoon"]);
        assert!(!t.game(start + Duration::from_secs(5))); // the same game, reconnected
        assert_eq!(names(&t), ["Typhoon"]);
        assert!(t.game(start + Duration::from_secs(3000)));
        assert!(t.picks.is_empty() && t.cards.is_empty());
    }

    #[test]
    fn scoreboard_corrects_picks() {
        let mut t = PickTracker::default();
        t.seen(offer(&["Goliath", "Eureka", "Typhoon"]));
        t.pointer(0.25, 0.5, false);
        t.missed();
        t.missed();
        t.seen(offer(&["Tank Engine", "ADAPt", "Firebrand"]));
        t.missed();
        t.missed(); // the cursor was never on a card
        let v = |n: &[&str]| n.iter().map(|s| s.to_string()).collect::<Vec<_>>();
        let shown = [
            v(&["Eureka", "Archmage"]), // the hourglass both use
            v(&["ADAPt", "Upgrade Immolate"]),
            v(&["Deft"]),
            v(&["Bread And Butter", "Zealot"]),
        ];
        t.confirm(&shown);
        assert_eq!(names(&t), ["Eureka", "ADAPt", "Deft"]);
        t.confirm(&shown);
        assert_eq!(t.picks.len(), 3, "nothing new the second time");
    }
}
