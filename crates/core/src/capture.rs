//! Leitura local dos sufixos de uma captura rápida. O título comum permanece literal.
use chrono::{Days, NaiveDate, NaiveTime};

use crate::{Due, View};

#[derive(Debug, PartialEq)]
pub struct Capture {
    pub title: String,
    pub due: Option<Due>,
    pub tags: Vec<String>,
}

fn time(word: &str) -> Option<NaiveTime> {
    let (hour, minute) = word.split_once(['h', 'H', ':'])?;
    let minute = if minute.is_empty() && !word.ends_with(':') { "00" } else { minute };
    if !(1..=2).contains(&hour.len()) || minute.len() != 2 || !hour.bytes().chain(minute.bytes()).all(|b| b.is_ascii_digit()) {
        return None;
    }
    NaiveTime::from_hms_opt(hour.parse().ok()?, minute.parse().ok()?, 0)
}

pub fn parse(input: &str, today: NaiveDate, view: View) -> Capture {
    let mut words: Vec<_> = input.split_whitespace().collect();
    let mut date = None;
    let mut hour = None;
    let mut tags = Vec::<String>::new();
    // Só projetos têm tags. Nos demais destinos, manter #palavras no título.
    let mut literal = Vec::new();
    while words.len() > 1 {
        let word = *words.last().unwrap();
        if let Some(tag) =
            word.strip_prefix('#').filter(|s| !s.is_empty() && s.chars().all(|c| c.is_alphanumeric() || matches!(c, '-' | '_')))
        {
            if matches!(view, View::Project(_)) {
                if !tags.iter().any(|t| t.to_lowercase() == tag.to_lowercase()) {
                    tags.push(tag.to_owned());
                }
            } else {
                literal.push(word);
            }
        } else if date.is_none() && word.eq_ignore_ascii_case("hoje") {
            date = Some(today);
        } else if date.is_none() && matches!(word.to_lowercase().as_str(), "amanhã" | "amanha") {
            date = today.checked_add_days(Days::new(1));
        } else if hour.is_none() {
            let Some(parsed) = time(word) else { break };
            hour = Some(parsed);
        } else {
            break;
        }
        words.pop();
    }
    words.extend(literal.into_iter().rev());
    tags.reverse();
    let date = date.or_else(|| match view {
        View::Upcoming => today.checked_add_days(Days::new(1)),
        View::Today => Some(today),
        _ => hour.map(|_| today),
    });
    Capture { title: words.join(" "), due: date.map(|date| Due { date, time: hour }), tags }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_only_recognized_suffixes_in_project_context() {
        let today = NaiveDate::from_ymd_opt(2026, 12, 31).unwrap();
        let read = |s| parse(s, today, View::Project(1));
        let c = read("Revisar checkout amanhã 14h #backend #ui-kit");
        assert_eq!(c.title, "Revisar checkout");
        assert_eq!(c.tags, ["backend", "ui-kit"]);
        assert_eq!(c.due.unwrap().date.to_string(), "2027-01-01");
        assert_eq!(c.due.unwrap().time.unwrap().to_string(), "14:00:00");
        assert_eq!(read("Ligar 9h05 HOJE").due, read("Ligar 09:05").due);
        assert_eq!(read("Visitar AMANHA").due.unwrap().date, today.succ_opt().unwrap());
        assert_eq!(read("Testar #QA #qa").tags.len(), 1);
        for title in ["hoje", "C# e #tags internas", "Ligar 25:00", "Revisar 12:", "Ligar 9h5", "Tarefa #"] {
            assert_eq!(read(title), Capture { title: title.into(), due: None, tags: vec![] });
        }
        let c = parse("Revisar amanhã 14h #backend", today, View::Inbox);
        assert_eq!(c.title, "Revisar #backend");
        assert!(c.tags.is_empty());
        assert_eq!(c.due.unwrap().date, today.succ_opt().unwrap());
        assert_eq!(parse("Ler", today, View::Upcoming).due.unwrap().date, today.succ_opt().unwrap());
        assert_eq!(parse("Ler", today, View::Today).due.unwrap().date, today);
        assert_eq!(parse("Ler", today, View::Inbox).due, None);
    }
}
