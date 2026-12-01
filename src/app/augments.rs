//! Finds the ARAM Mayhem augment cards in text read from the screen and rates them.

use crate::engine::AugmentCard;
use crate::meta::Augment;

/// One word read from a screen capture. x and w are its left edge and width
/// as fractions of the capture width, y and h its vertical center and height
/// as fractions of the capture height, so it works at any resolution.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct OcrWord {
    pub text: String,
    pub x: f64,
    pub w: f64,
    pub y: f64,
    pub h: f64,
}

/// One line of recognized text.
pub type OcrLine = Vec<OcrWord>;

/// Whether the augment cards should be read in this game. ARAM Mayhem is
/// played on Howling Abyss (map 12) and, unlike classic ARAM, does not report
/// "ARAM" as its game mode.
pub fn augment_mode(setting: &str, game_mode: &str, map_number: i32) -> bool {
    if setting == "off" || map_number != 12 {
        return false;
    }
    setting == "always" || !game_mode.eq_ignore_ascii_case("ARAM")
}

/// s lowercased and split into letter/digit words.
fn norm_words(s: &str) -> Vec<String> {
    s.to_lowercase()
        .split(|c: char| !c.is_alphanumeric())
        .filter(|w| !w.is_empty())
        .map(String::from)
        .collect()
}

fn levenshtein(a: &[char], b: &[char]) -> usize {
    let mut prev: Vec<usize> = (0..=b.len()).collect();
    let mut cur = vec![0; b.len() + 1];
    for i in 1..=a.len() {
        cur[0] = i;
        for j in 1..=b.len() {
            let cost = usize::from(a[i - 1] != b[j - 1]);
            cur[j] = (prev[j] + 1).min(cur[j - 1] + 1).min(prev[j - 1] + cost);
        }
        std::mem::swap(&mut prev, &mut cur);
    }
    prev[b.len()]
}

fn similarity(a: &str, b: &str) -> f64 {
    let (ra, rb): (Vec<char>, Vec<char>) = (a.chars().collect(), b.chars().collect());
    let n = ra.len().max(rb.len());
    if n == 0 {
        return 0.0;
    }
    1.0 - levenshtein(&ra, &rb) as f64 / n as f64
}

/// Splits a line into separate titles (fraction of capture width).
const MAX_WORD_GAP: f64 = 0.03;

#[derive(Clone, Debug)]
pub(crate) struct CardMatch {
    aug: Augment,
    x: f64,
    x_end: f64,
    /// Vertical center of the name's first and last line (the same for a
    /// name on one line) and its text height.
    y: f64,
    y_end: f64,
    h: f64,
    sim: f64,
}

#[derive(Default)]
struct NormLine {
    words: Vec<String>,
    xs: Vec<f64>,
    /// Right edge of each word.
    xe: Vec<f64>,
    ys: Vec<f64>,
    hs: Vec<f64>,
    used: Vec<bool>,
}

impl NormLine {
    fn free(&self) -> bool {
        !self.used.iter().any(|&u| u)
    }

    fn height(&self) -> f64 {
        self.hs.iter().fold(0.0, |m: f64, &h| m.max(h))
    }

    /// Whether b is the next line of a title that wraps onto two lines: just
    /// below this one and overlapping it sideways (titles are centered on
    /// their card).
    fn wraps_to(&self, b: &NormLine) -> bool {
        let h = self.height().max(b.height());
        let dy = b.ys[0] - self.ys[0];
        let (a0, a1) = (self.xs[0], self.xe[self.xe.len() - 1]);
        let (b0, b1) = (b.xs[0], b.xe[b.xe.len() - 1]);
        h > 0.0 && dy > 0.4 * h && dy < 2.2 * h && a0 < b1 && b0 < a1
    }
}

/// Finds the augment names among the recognized lines.
///
/// Lines are first cut wherever words are far apart, since OCR can join the
/// titles of cards side by side into one line. A name only matches a segment
/// about its own length, so names inside description sentences don't count.
/// Longer names are matched first and claim their words, so "Stats!" can't
/// also match inside "Stats on Stats on Stats!". OCR mistakes of a letter or
/// two are tolerated, except in short names, which must be read exactly.
pub(crate) fn match_cards(lines: &[OcrLine], augs: &[Augment]) -> Vec<CardMatch> {
    // Names are compared without spaces: the card titles are tightly spaced,
    // so OCR can read "Tank Engine" as "TankEngine" (or split a word).
    let mut names: Vec<(&Augment, Vec<String>, String)> = augs
        .iter()
        .filter_map(|a| {
            let w = norm_words(&a.name);
            (!w.is_empty()).then(|| {
                let flat = w.concat();
                (a, w, flat)
            })
        })
        .collect();
    names.sort_by_key(|n| std::cmp::Reverse(n.2.len()));

    let mut nls: Vec<NormLine> = Vec::new();
    for l in lines {
        let mut nl = NormLine::default();
        for (i, w) in l.iter().enumerate() {
            if i > 0 && w.x - (l[i - 1].x + l[i - 1].w) > MAX_WORD_GAP && !nl.words.is_empty() {
                nl.used = vec![false; nl.words.len()];
                nls.push(std::mem::take(&mut nl));
            }
            for part in norm_words(&w.text) {
                nl.words.push(part);
                nl.xs.push(w.x);
                nl.xe.push(w.x + w.w);
                nl.ys.push(w.y);
                nl.hs.push(w.h);
            }
        }
        if !nl.words.is_empty() {
            nl.used = vec![false; nl.words.len()];
            nls.push(nl);
        }
    }

    let mut out = Vec::new();
    for (aug, words, flat) in &names {
        // Short names must be read exactly.
        let need = if flat.len() <= 6 { 1.0 } else { 0.84 };
        let (mut best, mut bl, mut bs, mut bk) = (0.0, None, 0, 0);
        for (li, nl) in nls.iter().enumerate() {
            if nl.words.len() > words.len() + 1 {
                continue; // a sentence, not a title
            }
            if need == 1.0 && nl.words.len() > words.len() {
                continue; // short names must be the whole title
            }
            for k in 1..=words.len() + 1 {
                for s in 0..nl.words.len().saturating_sub(k - 1) {
                    if s + k > nl.words.len() || nl.used[s..s + k].iter().any(|&u| u) {
                        continue;
                    }
                    let sim = similarity(&nl.words[s..s + k].concat(), flat);
                    if sim > best {
                        (best, bl, bs, bk) = (sim, Some(li), s, k);
                    }
                }
            }
        }
        if let Some(bl) = bl.filter(|_| best >= need) {
            let nl = &mut nls[bl];
            for u in &mut nl.used[bs..bs + bk] {
                *u = true;
            }
            out.push(CardMatch {
                aug: (*aug).clone(),
                x: nl.xs[bs],
                x_end: nl.xe[bs + bk - 1],
                y: nl.ys[bs],
                y_end: nl.ys[bs],
                h: nl.hs[bs],
                sim: best,
            });
            continue;
        }
        // A long name can wrap onto a second line of its card ("Weapon of" /
        // "Destiny"): try two free lines, one under the other, as one title.
        if words.len() < 2 {
            continue;
        }
        let (mut best, mut pair) = (0.0, None);
        for (i, a) in nls.iter().enumerate() {
            if !a.free() || a.words.len() >= words.len() {
                continue;
            }
            for (j, b) in nls.iter().enumerate() {
                if i == j
                    || !b.free()
                    || a.words.len() + b.words.len() > words.len() + 1
                    || !a.wraps_to(b)
                {
                    continue;
                }
                let sim = similarity(&(a.words.concat() + &b.words.concat()), flat);
                if sim > best {
                    (best, pair) = (sim, Some((i, j)));
                }
            }
        }
        let Some((i, j)) = pair.filter(|_| best >= need) else {
            continue;
        };
        for k in [i, j] {
            nls[k].used.fill(true);
        }
        let (a, b) = (&nls[i], &nls[j]);
        out.push(CardMatch {
            aug: (*aug).clone(),
            x: a.xs[0].min(b.xs[0]),
            x_end: a.xe[a.xe.len() - 1].max(b.xe[b.xe.len() - 1]),
            y: a.ys[0],
            y_end: b.ys[0],
            h: a.height().max(b.height()),
            sim: best,
        });
    }
    out
}

/// Finds the augment cards in the recognized text and rates them, or returns
/// None when the text doesn't show an augment choice.
pub fn rate_cards(lines: &[OcrLine], augs: &[Augment]) -> Option<Vec<AugmentCard>> {
    offer_from(match_cards(lines, augs))
}

/// The rated cards and the horizontal center of each title.
pub(crate) fn read_offer(
    lines: &[OcrLine],
    augs: &[Augment],
) -> Option<(Vec<AugmentCard>, Vec<f64>)> {
    offer_at(match_cards(lines, augs))
}

/// Whether two names sit on the same line of the screen.
/// A title on two lines counts as on the row of either line.
fn same_row(a: &CardMatch, b: &CardMatch) -> bool {
    let tol = 0.6 * a.h.max(b.h);
    if tol == 0.0 {
        return a.y == b.y; // no positions (tests)
    }
    a.y - tol <= b.y_end && b.y - tol <= a.y_end
}

/// Keeps the names on the row with the most of them. Card titles sit side by
/// side on one row; a short augment name read from a card's description
/// ("Power" for POWER) sits on another one.
fn title_row(found: &[CardMatch]) -> Vec<CardMatch> {
    let mut best: Vec<CardMatch> = Vec::new();
    let mut best_sim = 0.0;
    for a in found {
        let row: Vec<CardMatch> = found.iter().filter(|b| same_row(a, b)).cloned().collect();
        let sim: f64 = row.iter().map(|b| b.sim).sum();
        if row.len() > best.len() || row.len() == best.len() && sim > best_sim {
            (best, best_sim) = (row, sim);
        }
    }
    best
}

/// Turns matches into the cards on screen, or None when the text doesn't
/// look like an augment choice (fewer than two names side by side on one row).
pub(crate) fn offer_from(found: Vec<CardMatch>) -> Option<Vec<AugmentCard>> {
    offer_at(found).map(|o| o.0)
}

fn offer_at(found: Vec<CardMatch>) -> Option<(Vec<AugmentCard>, Vec<f64>)> {
    let mut found = title_row(&found);
    if found.len() < 2 {
        return None;
    }
    if found.len() > 3 {
        found.sort_by(|a, b| {
            b.sim
                .partial_cmp(&a.sim)
                .unwrap_or(std::cmp::Ordering::Equal)
        });
        found.truncate(3);
    }
    found.sort_by(|a, b| a.x.partial_cmp(&b.x).unwrap_or(std::cmp::Ordering::Equal));
    if found[found.len() - 1].x - found[0].x < 0.12 {
        return None;
    }
    let mut cards: Vec<AugmentCard> = found
        .iter()
        .map(|f| AugmentCard {
            name: f.aug.name.clone(),
            tier: f.aug.tier,
            rank: f.aug.rank,
            top: f.aug.top,
            no_data: !f.aug.known && !f.aug.top,
            verdict: String::new(),
        })
        .collect();
    rate(&mut cards);
    Some((cards, found.iter().map(|f| (f.x + f.x_end) / 2.0).collect()))
}

/// 1 if a is the better pick, -1 if b is, 0 if they can't be told apart: the
/// better OP.GG tier wins, then the place in OP.GG's list for the champion.
/// Cards guessed to be somewhere in S to B (the data feed fallback) rank like
/// A cards and can't be told apart from each other.
fn compare_cards(a: &AugmentCard, b: &AugmentCard) -> i32 {
    let ta = if a.top { 1 } else { a.tier };
    let tb = if b.top { 1 } else { b.tier };
    if ta != tb {
        return if ta < tb { 1 } else { -1 };
    }
    if a.rank > 0 && b.rank > 0 && a.rank != b.rank {
        return if a.rank < b.rank { 1 } else { -1 };
    }
    0
}

/// Compares the cards on screen with each other. The one highest in OP.GG's
/// list for the champion says Take, whatever its tier, so there is always a
/// card to take even when all three are B. The others say Reroll: not this
/// one (each card can be rerolled on its own; with no rerolls left, just take
/// the Take card). Cards that can't be told apart from the best one (only the
/// data feed, no list) say Even. Cards OP.GG has no data for say "?".
fn rate(cards: &mut [AugmentCard]) {
    let mut best: Option<usize> = None;
    for i in 0..cards.len() {
        if cards[i].no_data {
            cards[i].verdict = "?".into();
            continue;
        }
        if best.is_none_or(|b| compare_cards(&cards[i], &cards[b]) > 0) {
            best = Some(i);
        }
    }
    let Some(best) = best else { return };
    let top = cards[best].clone();
    let tied = cards
        .iter()
        .filter(|c| !c.no_data && compare_cards(c, &top) == 0)
        .count();
    for c in cards.iter_mut() {
        if c.no_data {
            continue;
        }
        c.verdict = match compare_cards(c, &top) {
            0 if tied == 1 => "Take",
            0 => "Even",
            _ => "Reroll",
        }
        .into();
    }
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;

    use super::*;
    use crate::meta::merge_augments;

    fn aug(id: i32, name: &str, tier: i32, rank: i32) -> Augment {
        Augment {
            id,
            name: name.into(),
            known: true,
            tier,
            rank,
            ..Default::default()
        }
    }

    /// Page data: OP.GG's tier (0 = S, 1 = A, 2 = B) and place in its list.
    fn test_augs() -> Vec<Augment> {
        vec![
            aug(1, "Stats on Stats on Stats!", 1, 20),
            aug(2, "Stats!", 2, 45),
            aug(3, "King Me", 4, 120),
            aug(4, "Hand of Baron", 0, 3),
            aug(5, "Tooth Fairy", 5, 170),
            aug(6, "", 5, 180),
        ]
    }

    fn words(x: f64, s: &[&str]) -> OcrLine {
        s.iter()
            .enumerate()
            .map(|(i, w)| OcrWord {
                text: w.to_string(),
                x: x + i as f64 * 0.02,
                w: 0.015,
                ..Default::default()
            })
            .collect()
    }

    fn w(text: &str, x: f64, wd: f64) -> OcrWord {
        OcrWord {
            text: text.into(),
            x,
            w: wd,
            ..Default::default()
        }
    }

    fn verdicts(cards: Option<Vec<AugmentCard>>) -> String {
        let v: Vec<String> = cards
            .unwrap_or_default()
            .iter()
            .map(|c| format!("{}={}", c.name, c.verdict))
            .collect();
        format!("[{}]", v.join(" "))
    }

    #[test]
    fn match_cards_with_ocr_mistakes() {
        let lines = vec![
            words(0.05, &["Hand", "of", "Baran"]), // one wrong letter
            words(0.40, &["King", "Me"]),
            words(0.75, &["Stats", "on", "Stats", "on", "Stats!"]),
            words(0.40, &["Gain", "gold", "and", "stats"]), // description text
        ];
        assert_eq!(
            verdicts(offer_from(match_cards(&lines, &test_augs()))),
            "[Hand of Baron=Take King Me=Reroll Stats on Stats on Stats!=Reroll]"
        );
    }

    /// Where each title is centered, which tells the card under the cursor.
    #[test]
    fn title_centers() {
        let lines = vec![
            words(0.05, &["Hand", "of", "Baran"]),
            words(0.40, &["King", "Me"]),
        ];
        let (_, xs) = read_offer(&lines, &test_augs()).unwrap();
        assert!(
            (xs[0] - 0.0775).abs() < 1e-9 && (xs[1] - 0.4175).abs() < 1e-9,
            "{xs:?}"
        );
    }

    #[test]
    fn merged_line_and_short_names() {
        // OCR may join titles on the same row into one line.
        let merged = vec![
            w("Stats!", 0.1, 0.03),
            w("Tooth", 0.45, 0.03),
            w("Fairy", 0.485, 0.03),
            w("King", 0.8, 0.025),
            w("Me", 0.83, 0.015),
        ];
        assert_eq!(
            verdicts(offer_from(match_cards(&[merged], &test_augs()))),
            "[Stats!=Take Tooth Fairy=Reroll King Me=Reroll]"
        );
        // A short name read wrong must not match, nor one inside a sentence.
        let got = match_cards(
            &[
                words(0.1, &["Stal5!"]),
                words(0.5, &["Gain", "bonus", "stats", "each", "level"]),
            ],
            &test_augs(),
        );
        assert!(
            got.is_empty(),
            "short names need an exact, standalone read, got {got:?}"
        );
    }

    /// The card titles are tightly spaced, so OCR can run words together
    /// ("TankEngine") or break one up.
    #[test]
    fn tightly_spaced_titles() {
        let augs = vec![
            aug(1, "Tank Engine", 0, 2),
            aug(2, "Tank It Or Leave It", 5, 178),
            aug(3, "Shrink Engine", 4, 74),
            aug(4, "Titan's Resolve", 1, 13),
        ];
        let lines = vec![
            words(0.1, &["TankEngine"]),
            words(0.4, &["TankItOr", "LeaveIt"]),
            words(0.7, &["Titan's", "Reso", "lve"]),
        ];
        assert_eq!(
            verdicts(rate_cards(&lines, &augs)),
            "[Tank Engine=Take Tank It Or Leave It=Reroll Titan's Resolve=Reroll]"
        );
    }

    #[test]
    fn no_offer_from_stray_text() {
        assert!(
            offer_from(match_cards(&[words(0.3, &["King", "Me"])], &test_augs())).is_none(),
            "one name is not an offer"
        );
        // Two names in the same spot (a tooltip) are not cards side by side.
        let lines = [
            words(0.3, &["King", "Me"]),
            words(0.31, &["Hand", "of", "Baron"]),
        ];
        assert!(
            offer_from(match_cards(&lines, &test_augs())).is_none(),
            "names in one place are not an offer"
        );
    }

    #[test]
    fn augment_modes() {
        for (setting, mode, map, want) in [
            ("auto", "KIWI", 12, true),
            ("auto", "ARAM", 12, false),
            ("always", "ARAM", 12, true),
            ("off", "KIWI", 12, false),
            ("auto", "CLASSIC", 11, false),
        ] {
            assert_eq!(
                augment_mode(setting, mode, map),
                want,
                "{setting} {mode} {map}"
            );
        }
    }

    #[test]
    fn cards_without_stats() {
        let mut augs = vec![
            Augment {
                id: 7,
                name: "First-Aid Kit".into(),
                ..Default::default()
            },
            Augment {
                id: 8,
                name: "ADAPt".into(),
                ..Default::default()
            },
        ];
        augs.extend(test_augs());
        let cards = rate_cards(
            &[
                words(0.1, &["King", "Me"]),
                words(0.4, &["First-Aid", "Kit"]),
                words(0.7, &["Hand", "of", "Baron"]),
            ],
            &augs,
        );
        assert!(cards.as_ref().unwrap()[1].no_data);
        assert_eq!(
            verdicts(cards),
            "[King Me=Reroll First-Aid Kit=? Hand of Baron=Take]"
        );
        // Cards without stats are still recognized, so the choice is shown.
        let cards = rate_cards(
            &[words(0.1, &["First-Aid", "Kit"]), words(0.7, &["ADAPt"])],
            &augs,
        )
        .unwrap();
        assert!(
            cards.len() == 2 && cards[0].no_data && cards[1].no_data,
            "{cards:?}"
        );
    }

    /// B tier and below say Reroll; of the S and A cards, the one highest on
    /// OP.GG's list says Take.
    #[test]
    fn reroll_and_list_order() {
        let augs = vec![
            aug(1, "Armored Impact", 0, 1),
            aug(2, "Goliath", 0, 6),
            aug(3, "Titan's Resolve", 1, 13),
            aug(4, "Multishot", 2, 46),
            aug(5, "Overloaded", 3, 92),
            aug(6, "Upgrade Zhonya's", 5, 138),
            aug(7, "Escape Plan", 1, 11),
            aug(8, "Lonely Warrior", 1, 26),
            aug(9, "Leg Day", 1, 42),
            aug(10, "Pinball", 2, 52),
            aug(11, "Snowday", 2, 51),
        ];
        let cases: [(&[&str], &str); 7] = [
            (
                &["Titan's Resolve", "Goliath", "Multishot"],
                "[Titan's Resolve=Reroll Goliath=Take Multishot=Reroll]",
            ),
            (
                &["Goliath", "Armored Impact", "Titan's Resolve"],
                "[Goliath=Reroll Armored Impact=Take Titan's Resolve=Reroll]",
            ),
            // No S or A card: the highest in the list is still the one to take.
            (
                &["Multishot", "Overloaded", "Upgrade Zhonya's"],
                "[Multishot=Take Overloaded=Reroll Upgrade Zhonya's=Reroll]",
            ),
            (&["Pinball", "Multishot"], "[Pinball=Reroll Multishot=Take]"),
            (
                &["Pinball", "Snowday", "Multishot"],
                "[Pinball=Reroll Snowday=Reroll Multishot=Take]",
            ),
            (
                &["Overloaded", "Titan's Resolve", "Upgrade Zhonya's"],
                "[Overloaded=Reroll Titan's Resolve=Take Upgrade Zhonya's=Reroll]",
            ),
            // Three A cards: the bottom, the middle and the top of the A list.
            (
                &["Leg Day", "Lonely Warrior", "Escape Plan"],
                "[Leg Day=Reroll Lonely Warrior=Reroll Escape Plan=Take]",
            ),
        ];
        for (names, want) in cases {
            let lines: Vec<OcrLine> = names
                .iter()
                .enumerate()
                .map(|(i, n)| words(0.1 + 0.3 * i as f64, &[n]))
                .collect();
            assert_eq!(verdicts(rate_cards(&lines, &augs)), want);
        }
        // With only OP.GG's data feed (no list): it has tiers 3 to 5, and
        // augments missing from it are somewhere in S to B. The real offer
        // from a Soraka game:
        let names: BTreeMap<i32, String> = [
            (1318, "Upgrade Zhonya's"),
            (1037, "First-Aid Kit"),
            (1205, "ADAPt"),
        ]
        .map(|(k, v)| (k, v.to_string()))
        .into();
        let feed = merge_augments(
            &[Augment {
                id: 1318,
                name: "Upgrade Zhonya's".into(),
                known: true,
                tier: 4,
                ..Default::default()
            }],
            &names,
        );
        let lines = [
            words(0.1, &["Upgrade", "Zhonya's"]),
            words(0.4, &["First-Aid", "Kit"]),
            words(0.7, &["ADAPt"]),
        ];
        assert_eq!(
            verdicts(rate_cards(&lines, &feed)),
            "[Upgrade Zhonya's=Reroll First-Aid Kit=Even ADAPt=Even]"
        );
    }

    #[test]
    fn description_words_are_not_cards() {
        let augs = vec![
            Augment {
                id: 1,
                name: "Upgrade Zhonya's".into(),
                known: true,
                tier: 4,
                ..Default::default()
            },
            Augment {
                id: 2,
                name: "First-Aid Kit".into(),
                top: true,
                ..Default::default()
            },
            Augment {
                id: 3,
                name: "ADAPt".into(),
                top: true,
                ..Default::default()
            },
            Augment {
                id: 4,
                name: "POWER".into(),
                known: true,
                tier: 3,
                ..Default::default()
            },
        ];
        let at = |x: f64, y: f64, s: &[&str]| -> OcrLine {
            words(x, s)
                .into_iter()
                .map(|w| OcrWord { y, h: 0.08, ..w })
                .collect()
        };
        // ADAPt was misread, and a description line was split so "Power" stands alone.
        let lines = [
            at(0.10, 0.40, &["Upgrade", "Zhonya's"]),
            at(0.42, 0.40, &["First-Aid", "Kit"]),
            at(0.75, 0.41, &["ADAP1"]),
            at(0.62, 0.62, &["Power"]),
        ];
        let cards = rate_cards(&lines, &augs).unwrap();
        assert!(
            cards.len() == 2
                && cards[0].name == "Upgrade Zhonya's"
                && cards[1].name == "First-Aid Kit",
            "{cards:?}"
        );
    }

    /// Long names wrap onto a second line on their card.
    #[test]
    fn title_on_two_lines() {
        let augs = vec![
            aug(1, "Weapon of Destiny", 1, 9),
            aug(2, "Tank Engine", 0, 2),
            aug(3, "King Me", 4, 120),
        ];
        let at = |x: f64, y: f64, s: &[&str]| -> OcrLine {
            words(x, s)
                .into_iter()
                .map(|w| OcrWord { y, h: 0.08, ..w })
                .collect()
        };
        for second in [0.47, 0.50] {
            let lines = [
                at(0.10, 0.44, &["Tank", "Engine"]),
                at(0.40, 0.40, &["Weapon", "of"]),
                at(0.41, second, &["Destiny"]),
                at(0.72, 0.44, &["King", "Me"]),
            ];
            assert_eq!(
                verdicts(rate_cards(&lines, &augs)),
                "[Tank Engine=Take Weapon of Destiny=Reroll King Me=Reroll]",
                "second line at {second}"
            );
        }
        // A line far below (description text) is not the rest of the title.
        let lines = [
            at(0.10, 0.44, &["Tank", "Engine"]),
            at(0.40, 0.40, &["Weapon", "of"]),
            at(0.41, 0.70, &["Destiny"]),
        ];
        let got = match_cards(&lines, &augs);
        assert!(got.iter().all(|m| m.aug.id != 1), "{got:?}");
    }
}
