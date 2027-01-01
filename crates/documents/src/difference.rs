//! Merges two changes of the same text. Nobody has to choose a side: what either of them wrote is in the result.

use std::{
    cmp::Ordering,
    ops::Range,
    time::{Duration, Instant},
};

use similar::{Algorithm, DiffOp, capture_diff_slices_deadline};

/// After this, the rest of a very different text counts as replaced.
pub(crate) const PATIENCE: Duration = Duration::from_millis(200);

/// Pairs of lines in one change. Larger ones are compared word by word without looking for pairs.
const MOST_COMPARED: usize = 10_000;

/// Replaces a part of a text. Places are counted in Unicode characters.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Edit {
    pub(crate) at: Range<usize>,
    pub(crate) text: String,
}

/// What to do with `ours`, so that it also has what changed from `base` to `theirs`. The last place comes first, so
/// that no edit moves the place of the next one.
pub(crate) fn edits(base: &str, ours: &str, theirs: &str) -> Vec<Edit> {
    let mine = changes(base, ours);
    let mut edits = Vec::new();
    for change in changes(base, theirs) {
        if mine.contains(&change) {
            continue;
        }
        let Edit { at, text } = change;
        let beside = || mine.iter().filter(|own| own.at.start < at.end && at.start < own.at.end);
        // What they removed, as far as it is still there.
        let mut from = at.start;
        for own in beside() {
            if own.at.start > from {
                edits.push(Edit { at: shifted(&mine, from..own.at.start), text: String::new() });
            }
            from = from.max(own.at.end);
        }
        if from < at.end {
            edits.push(Edit { at: shifted(&mine, from..at.end), text: String::new() });
        }
        if !text.is_empty() && !beside().any(|own| own.text.contains(&text)) {
            let end = after(&mine, at.end);
            edits.push(Edit { at: end..end, text });
        }
    }
    edits.reverse();
    edits
}

/// `ours` with what changed from `base` to `theirs`.
pub(crate) fn merged(base: &str, ours: &str, theirs: &str) -> String {
    let mut letters: Vec<char> = ours.chars().collect();
    for Edit { at, text } in edits(base, ours, theirs) {
        letters.splice(at, text.chars());
    }
    letters.into_iter().collect()
}

/// Where a part of the old text that is still there is now.
fn shifted(changes: &[Edit], part: Range<usize>) -> Range<usize> {
    let start = after(changes, part.start);
    start..start + part.len()
}

/// The place behind everything that is new at this one.
fn after(changes: &[Edit], place: usize) -> usize {
    let before = changes.iter().take_while(|change| change.at.start <= place);
    before.fold(place, |now, Edit { at, text }| {
        let gone = at.end.min(place.max(at.start)) - at.start;
        now + text.chars().count() - gone
    })
}

/// What was done to `old`, in the order of the text. Words are replaced as a whole.
fn changes(old: &str, new: &str) -> Vec<Edit> {
    let until = Instant::now() + PATIENCE;
    let (old_lines, new_lines): (Vec<_>, Vec<_>) =
        (old.split_inclusive('\n').collect(), new.split_inclusive('\n').collect());
    let mut found: Vec<Edit> = Vec::new();
    let mut place = 0;
    for operation in capture_diff_slices_deadline(Algorithm::Patience, &old_lines, &new_lines, Some(until)) {
        let old = old_lines.get(operation.old_range()).unwrap_or_default();
        let new = new_lines.get(operation.new_range()).unwrap_or_default();
        let start = place;
        place += old.iter().map(|line| line.chars().count()).sum::<usize>();
        if !matches!(operation, DiffOp::Equal { .. }) {
            add_lines(&mut found, start, (old, new), until);
        }
    }
    found
}

/// Compares each line with the one that it became. A new line between them stays a whole one.
fn add_lines(found: &mut Vec<Edit>, mut place: usize, (old, new): (&[&str], &[&str]), until: Instant) {
    let (mut old_from, mut new_from) = (0, 0);
    let end = (old.len(), new.len());
    for (old_at, new_at) in alike(old, new).into_iter().chain([end]) {
        for (old_range, new_range) in
            [(old_from..old_at, new_from..new_at), (old_at..old_at + 1, new_at..new_at + 1)]
        {
            let (before, after) = (part(old, old_range), part(new, new_range));
            if before != after {
                add_words(found, place, &before, &after, until);
            }
            place += before.chars().count();
        }
        (old_from, new_from) = (old_at + 1, new_at + 1);
    }
}

/// Which lines are mostly the same, in order. The best ones together, not one after the other.
pub(crate) fn alike(old: &[&str], new: &[&str]) -> Vec<(usize, usize)> {
    if old.len() * new.len() > MOST_COMPARED {
        return Vec::new();
    }
    let old_words: Vec<_> = old.iter().map(|line| sorted_words(line)).collect();
    let new_words: Vec<_> = new.iter().map(|line| sorted_words(line)).collect();
    // For the lines from here on: how alike the best ones are, and which these are, as a list of steps.
    let width = new.len() + 1;
    let mut best = vec![0; width * (old.len() + 1)];
    let score =
        |best: &[usize], row: usize, column: usize| best.get(row * width + column).copied().unwrap_or(0);
    for (row, before) in old_words.iter().enumerate().rev() {
        for (column, after) in new_words.iter().enumerate().rev() {
            let pair = likeness(before, after);
            let paired = if pair > 0 { pair + score(&best, row + 1, column + 1) } else { 0 };
            let most = paired.max(score(&best, row + 1, column)).max(score(&best, row, column + 1));
            if let Some(cell) = best.get_mut(row * width + column) {
                *cell = most;
            }
        }
    }
    let (mut row, mut column, mut pairs) = (0, 0, Vec::new());
    while let (Some(before), Some(after)) = (old_words.get(row), new_words.get(column)) {
        let (most, pair) = (score(&best, row, column), likeness(before, after));
        if pair > 0 && most == pair + score(&best, row + 1, column + 1) {
            pairs.push((row, column));
            (row, column) = (row + 1, column + 1);
        } else if most == score(&best, row + 1, column) {
            row += 1;
        } else {
            column += 1;
        }
    }
    pairs
}

fn sorted_words(line: &str) -> Vec<&str> {
    let mut all: Vec<_> = words(line).into_iter().filter(|word| !word.trim().is_empty()).collect();
    all.sort_unstable();
    all
}

/// From 0 to 100. Zero if less than half of the words are the same.
fn likeness(one: &[&str], other: &[&str]) -> usize {
    let (mut left, mut right, mut same) = (one.iter().peekable(), other.iter().peekable(), 0_usize);
    while let (Some(a), Some(b)) = (left.peek(), right.peek()) {
        match a.cmp(b) {
            Ordering::Less => drop(left.next()),
            Ordering::Greater => drop(right.next()),
            Ordering::Equal => {
                same += 1;
                left.next();
                right.next();
            }
        }
    }
    let share = (200 * same).checked_div(one.len() + other.len()).unwrap_or(0);
    if share >= 50 { share } else { 0 }
}

fn part(pieces: &[&str], range: Range<usize>) -> String {
    pieces.get(range).unwrap_or_default().concat()
}

fn add_words(found: &mut Vec<Edit>, mut place: usize, old: &str, new: &str, until: Instant) {
    let (old_words, new_words) = (words(old), words(new));
    // Since the last change in these lines.
    let mut same: Option<String> = None;
    for operation in capture_diff_slices_deadline(Algorithm::Myers, &old_words, &new_words, Some(until)) {
        let (old, new) = (part(&old_words, operation.old_range()), part(&new_words, operation.new_range()));
        let start = place;
        place += old.chars().count();
        if matches!(operation, DiffOp::Equal { .. }) {
            // There can be several in a row.
            same.get_or_insert_default().push_str(&old);
            continue;
        }
        // Two words with only a space in between are one change, or the result would be a mixture.
        let is_near =
            same.as_ref().is_some_and(|same| !same.contains(|c: char| c.is_alphanumeric() || c == '\n'));
        match (found.last_mut(), same.take()) {
            (Some(last), Some(same)) if is_near && last.at.end + same.chars().count() == start => {
                last.at.end = place;
                last.text.push_str(&same);
                last.text.push_str(&new);
            }
            _ => found.push(Edit { at: start..place, text: new }),
        }
    }
}

/// Words, spaces between them, and each other character.
fn words(text: &str) -> Vec<&str> {
    let kind = |letter: char| match letter {
        '\n' | '\r' => 0,
        _ if letter.is_alphanumeric() => 1,
        _ if letter.is_whitespace() => 2,
        _ => 0,
    };
    let mut words = Vec::new();
    let mut start = 0;
    let mut last = 0;
    for (place, letter) in text.char_indices() {
        let now = kind(letter);
        if place > start && (now == 0 || now != last) {
            words.extend(text.get(start..place));
            start = place;
        }
        last = now;
    }
    words.extend(text.get(start..).filter(|rest| !rest.is_empty()));
    words
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn both_changes_are_in_the_result() {
        for (base, ours, theirs, expected) in [
            ("a b c", "a b c", "a b c", "a b c"),
            ("one two three", "one 2 three", "one two 3", "one 2 3"),
            ("one\ntwo\n", "zero\none\ntwo\n", "one\ntwo\nthree\n", "zero\none\ntwo\nthree\n"),
            ("", "ours", "theirs", "ourstheirs"),
            ("red", "red", "", ""),
            ("a red car", "a blue car", "a blue car", "a blue car"),
            ("a red car", "a blue car", "a green car", "a bluegreen car"),
            ("a red car", "a car", "a red car!", "a car!"),
            (
                "keep this line\nand this\n",
                "keep this nice line\nand this\n",
                "and this\n",
                "nice and this\n",
            ),
            (
                "- [ ] Warm bags\n- [ ] Tent\n",
                "- [ ] Warm bags and mats\n- [ ] Tent\n",
                "- [x] Warm bags\n- [ ] Head torches\n- [ ] Tent\n",
                "- [x] Warm bags and mats\n- [ ] Head torches\n- [ ] Tent\n",
            ),
            // The tick belongs to the bags, although the new line before them begins the same way.
            (
                "- [ ] Warm bags\n",
                "- [x] Warm bags\n",
                "- [ ] Warm socks\n- [ ] Warm bags and mats\n",
                "- [ ] Warm socks\n- [x] Warm bags and mats\n",
            ),
            ("größe 🥾 a", "größe 🥾 b", "Größe 🥾 a", "Größe 🥾 b"),
        ] {
            assert_eq!(merged(base, ours, theirs), expected, "{base:?} {ours:?} {theirs:?}");
        }
    }

    #[test]
    fn one_side_alone_always_wins() {
        let mut random = fastrand::Rng::with_seed(4);
        let mut text = |most: usize| -> String {
            (0..random.usize(..most))
                .map(|_| ["a", "b", " ", "\n", "ö", ". ", "word"][random.usize(..7)])
                .collect()
        };
        for _ in 0..3000 {
            let (base, new) = (text(30), text(30));
            assert_eq!(merged(&base, &base, &new), new, "{base:?} {:?}", changes(&base, &new));
            assert_eq!(merged(&base, &new, &base), new, "{base:?}");
            assert_eq!(merged(&base, &new, &new), new, "{base:?}");
            // Anything else only must not fail.
            merged(&base, &new, &text(30));
        }
    }

    #[test]
    fn a_text_falls_apart_into_words() {
        assert_eq!(words("Hi, größe  🥾\r\n\n"), ["Hi", ",", " ", "größe", "  ", "🥾", "\r", "\n", "\n"]);
        assert_eq!(words("").len(), 0);
    }
}
