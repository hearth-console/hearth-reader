//! What the books are called. Files are named in many ways, and servers often
//! give those names as titles: what they mean is found here, once.

/// The words before a number, in small letters.
const VOLUME: [&str; 8] = ["volume", "tome", "vol", "band", "tomo", "livre", "t", "v"];
const CHAPTER: [&str; 9] = [
    "chapter", "chapitre", "episode", "épisode", "chap", "ch", "ep", "c", "#",
];

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum Kind {
    /// Its title is all that is known.
    #[default]
    Other,
    Volume,
    Chapter,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct Name {
    pub kind: Kind,
    /// As it is read: "3", or "12.5".
    pub number: String,
    /// Empty when there is only a number.
    pub title: String,
}

impl Name {
    pub fn volume(number: &str) -> Self {
        Self {
            kind: Kind::Volume,
            number: plain(number),
            title: String::new(),
        }
    }

    pub fn chapter(number: &str) -> Self {
        Self {
            kind: Kind::Chapter,
            number: plain(number),
            title: String::new(),
        }
    }

    pub fn titled(title: &str) -> Self {
        Self {
            title: title.to_owned(),
            ..Self::default()
        }
    }

    /// The name of a file without its extension, or a title made from it, among
    /// those of `series`.
    pub fn read(name: &str, series: &str) -> Self {
        let tidy = tidy(name);
        let rest = after_series(&tidy, series);
        let Some((kind, number, title)) = numbered(rest) else {
            return Self::titled(if rest.is_empty() { &tidy } else { rest });
        };
        Self {
            kind,
            number: plain(number),
            title: title
                .trim_start_matches([' ', '-', '–', ':', '.', ','])
                .trim()
                .to_owned(),
        }
    }
}

/// Without what is between brackets, which tells who made the file, nor the
/// signs that stand for spaces.
fn tidy(name: &str) -> String {
    let mut depth = 0_usize;
    let kept: String = name
        .chars()
        .filter(|c| match c {
            '(' | '[' | '{' => {
                depth += 1;
                false
            }
            ')' | ']' | '}' => {
                depth = depth.saturating_sub(1);
                false
            }
            _ => depth == 0,
        })
        .map(|c| if c == '_' { ' ' } else { c })
        .collect();
    let words: Vec<&str> = kept.split_whitespace().collect();
    if words.is_empty() {
        return name.trim().to_owned();
    }
    words.join(" ")
}

/// What follows the title of the series, if it comes first.
fn after_series<'a>(name: &'a str, series: &str) -> &'a str {
    let mut rest = name.chars();
    for expected in series.chars() {
        let found = rest.next();
        if !found.is_some_and(|c| c.to_lowercase().eq(expected.to_lowercase())) {
            return name;
        }
    }
    let rest = rest.as_str();
    // "Bones" is not in the series "Bone".
    if rest.starts_with(char::is_alphanumeric) {
        return name;
    }
    rest.trim_start_matches([' ', '-', '–', ':', '.', ','])
}

/// The number that a name starts with, what it counts, and what follows.
fn numbered(name: &str) -> Option<(Kind, &str, &str)> {
    let starts = |words: &[&str]| {
        words.iter().find_map(|word| {
            let head = name.get(..word.len())?;
            if head.to_lowercase() != *word {
                return None;
            }
            let rest = name.get(word.len()..)?;
            let rest = rest.trim_start_matches(['.', ' ']);
            rest.starts_with(|c: char| c.is_ascii_digit())
                .then_some(rest)
        })
    };
    let (kind, rest) = if let Some(rest) = starts(&VOLUME) {
        (Kind::Volume, rest)
    } else if let Some(rest) = starts(&CHAPTER) {
        (Kind::Chapter, rest)
    } else {
        // A number alone: most series are cut in volumes.
        (Kind::Volume, name)
    };
    let digits = rest
        .find(|c: char| !c.is_ascii_digit() && c != '.')
        .unwrap_or(rest.len());
    let (number, title) = rest.split_at(digits);
    let number = number.trim_end_matches('.');
    // "2001 Nights" and "20th Century Boys" are titles.
    let ends = title.is_empty() || title.starts_with([' ', '-', '–', ':', ',']);
    let is_word = title.starts_with(' ') && rest.len() == name.len();
    let is_title = is_word && !title.trim_start().starts_with(['-', '–', ':']);
    (!number.is_empty() && ends && !is_title).then_some((kind, number, title))
}

/// Without the zeros that only put files in order.
fn plain(number: &str) -> String {
    let (whole, part) = number.split_once('.').unwrap_or((number, ""));
    let whole = whole.trim_start_matches('0');
    let whole = if whole.is_empty() { "0" } else { whole };
    match part.trim_end_matches('0') {
        "" => whole.to_owned(),
        part => format!("{whole}.{part}"),
    }
}

/// Puts names in the order in which people count: "2" before "10".
pub fn order(a: &str, b: &str) -> std::cmp::Ordering {
    let (mut a, mut b) = (a, b);
    loop {
        let (first, second) = (chunk(&mut a), chunk(&mut b));
        let order = match (first, second) {
            (None, None) => return std::cmp::Ordering::Equal,
            (None, _) => return std::cmp::Ordering::Less,
            (_, None) => return std::cmp::Ordering::Greater,
            (Some(first), Some(second)) => {
                if first.starts_with(is_digit) && second.starts_with(is_digit) {
                    let (first, second) = (
                        first.trim_start_matches('0'),
                        second.trim_start_matches('0'),
                    );
                    first.len().cmp(&second.len()).then(first.cmp(second))
                } else {
                    first.to_lowercase().cmp(&second.to_lowercase())
                }
            }
        };
        if order.is_ne() {
            return order;
        }
    }
}

fn is_digit(c: char) -> bool {
    c.is_ascii_digit()
}

/// Takes the digits, or the rest, that `text` starts with.
fn chunk<'a>(text: &mut &'a str) -> Option<&'a str> {
    let first = text.chars().next()?;
    let end = text
        .find(|c| is_digit(c) != is_digit(first))
        .unwrap_or(text.len());
    let (chunk, rest) = text.split_at(end);
    *text = rest;
    Some(chunk)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_name_is_read_as_people_do() {
        use Kind::{Chapter, Other, Volume};
        for (name, series, kind, number, title) in [
            ("Blake T01", "Blake", Volume, "1", ""),
            (
                "Blake - Tome 12 - The Tower (2019) [Scan]",
                "Blake",
                Volume,
                "12",
                "The Tower",
            ),
            ("blake v003", "Blake", Volume, "3", ""),
            ("Blake 04", "Blake", Volume, "4", ""),
            ("Blake Chapter 10.50", "Blake", Chapter, "10.5", ""),
            ("Blake #7", "Blake", Chapter, "7", ""),
            ("Blake_c001_The_start", "Blake", Chapter, "1", "The start"),
            ("Vol.2", "Blake", Volume, "2", ""),
            ("01 - The start", "Blake", Volume, "1", "The start"),
            ("Blakes", "Blake", Other, "", "Blakes"),
            ("Blake", "Blake", Other, "", "Blake"),
            ("2001 Nights", "Stories", Other, "", "2001 Nights"),
            ("20th Century", "Stories", Other, "", "20th Century"),
            ("Tomorrow", "Stories", Other, "", "Tomorrow"),
            ("(untitled)", "Stories", Other, "", "(untitled)"),
            ("Épisode 3", "Blake", Chapter, "3", ""),
        ] {
            let expected = Name {
                kind,
                number: number.to_owned(),
                title: title.to_owned(),
            };
            assert_eq!(Name::read(name, series), expected, "{name}");
        }
    }

    #[test]
    fn numbers_are_in_order() {
        let mut names = ["p10", "P2", "p1b", "p01", "cover", "p"];
        names.sort_by(|a, b| order(a, b));
        assert_eq!(names, ["cover", "p", "p01", "p1b", "P2", "p10"]);
    }
}
