//! Ranking para a paleta. A consulta é preparada uma vez, os títulos não alocam.
fn fold(c: char) -> char {
    match c {
        'á' | 'à' | 'â' | 'ã' | 'Á' | 'À' | 'Â' | 'Ã' => 'a',
        'é' | 'ê' | 'É' | 'Ê' => 'e',
        'í' | 'Í' => 'i',
        'ó' | 'ô' | 'õ' | 'Ó' | 'Ô' | 'Õ' => 'o',
        'ú' | 'ü' | 'Ú' | 'Ü' => 'u',
        'ç' | 'Ç' => 'c',
        _ => c.to_ascii_lowercase(),
    }
}

pub(crate) struct Query(Vec<char>);

impl Query {
    pub fn new(text: &str) -> Self {
        Self(text.trim().chars().map(fold).collect())
    }

    pub fn score(&self, text: &str) -> Option<i32> {
        let mut rest = self.0.as_slice();
        let mut score = 0;
        let mut boundary = true;
        let mut contiguous = false;
        for (index, c) in text.chars().enumerate() {
            let Some((&next, tail)) = rest.split_first() else { break };
            if fold(c) == next {
                score += if index == 0 {
                    25
                } else if contiguous {
                    14
                } else if boundary {
                    10
                } else {
                    1
                };
                rest = tail;
                contiguous = true;
            } else {
                score -= 1;
                contiguous = false;
            }
            boundary = !c.is_alphanumeric();
        }
        rest.is_empty().then_some(score)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ranks_prefixes_and_word_starts_and_handles_portuguese() {
        let q = Query::new(" ac ");
        assert!(q.score("Ação") > q.score("Uma ação"));
        assert!(q.score("Uma ação") > q.score("Uma alocação"));
        assert_eq!(q.score("casa"), None);
        assert_eq!(Query::new("").score("todo"), Some(0));
        assert!(Query::new("aut doc").score("Autenticação e documentação").is_some());
    }
}
