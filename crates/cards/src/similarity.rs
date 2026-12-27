pub const SIMILAR: f32 = 0.6;
// Cosine of BGE-M3: paraphrases and questions differing in one term overlap around it, so it only flags.
pub const SIMILAR_MEANING: f32 = 0.83;
const COMPARED_CHARS: usize = 600;

fn invisible(c: char) -> bool {
    matches!(c, '\u{ad}' | '\u{200b}'..='\u{200f}' | '\u{2060}' | '\u{feff}')
}

fn combining(c: char) -> bool {
    matches!(c, '\u{300}'..='\u{36f}')
}

fn unaccented(c: char) -> Option<&'static str> {
    Some(match c {
        'à' | 'á' | 'â' | 'ã' | 'ä' | 'å' | 'ā' | 'ă' | 'ą' => "a",
        'ç' | 'ć' | 'ĉ' | 'ċ' | 'č' => "c",
        'ď' => "d",
        'è' | 'é' | 'ê' | 'ë' | 'ē' | 'ĕ' | 'ė' | 'ę' | 'ě' => "e",
        'ĝ' | 'ğ' | 'ġ' | 'ģ' => "g",
        'ĥ' => "h",
        'ì' | 'í' | 'î' | 'ï' | 'ĩ' | 'ī' | 'ĭ' | 'į' => "i",
        'ĵ' => "j",
        'ķ' => "k",
        'ĺ' | 'ļ' | 'ľ' => "l",
        'ñ' | 'ń' | 'ņ' | 'ň' => "n",
        'ò' | 'ó' | 'ô' | 'õ' | 'ö' | 'ō' | 'ŏ' | 'ő' => "o",
        'ŕ' | 'ŗ' | 'ř' => "r",
        'ś' | 'ŝ' | 'ş' | 'š' | 'ș' => "s",
        'ţ' | 'ť' | 'ț' => "t",
        'ù' | 'ú' | 'û' | 'ü' | 'ũ' | 'ū' | 'ŭ' | 'ů' | 'ű' | 'ų' => "u",
        'ŵ' => "w",
        'ý' | 'ÿ' | 'ŷ' => "y",
        'ź' | 'ż' | 'ž' => "z",
        'œ' => "oe",
        'æ' => "ae",
        _ => return None,
    })
}

pub fn normalize(text: &str) -> String {
    // Uppercasing first folds pairs that lowercasing alone keeps apart, such as ß/SS.
    let lowered = text.to_uppercase().to_lowercase();
    let mut plain = String::with_capacity(lowered.len());
    let mut latin = false;
    for c in lowered.chars().filter(|c| !invisible(*c)) {
        // Marks are dropped only after a Latin letter: elsewhere they make another letter.
        if combining(c) && latin {
            continue;
        }
        match unaccented(c) {
            Some(base) => plain.push_str(base),
            None => plain.push(c),
        }
        latin = unaccented(c).is_some() || c.is_ascii_alphabetic();
    }
    let words: Vec<&str> = plain.split_whitespace().collect();
    words.join(" ")
}

#[derive(Debug, Clone, Default)]
pub struct Trigrams(Vec<[char; 3]>);

impl Trigrams {
    pub fn of(text: &str) -> Self {
        let end = text.char_indices().nth(COMPARED_CHARS).map_or(text.len(), |(at, _)| at);
        let mut found = Vec::new();
        for word in text[..end]
            .split(|c: char| !c.is_alphanumeric())
            .filter(|word| !word.is_empty())
        {
            let padded: Vec<char> = [' ', ' '].into_iter().chain(word.chars()).chain([' ']).collect();
            found.extend(padded.windows(3).map(|three| [three[0], three[1], three[2]]));
        }
        found.sort_unstable();
        found.dedup();
        Self(found)
    }

    pub fn resembles(&self, other: &Self) -> Option<f32> {
        let (mine, theirs) = (self.0.len(), other.0.len());
        // The smaller set bounds the score, so most pairs are refused without being compared.
        if mine.min(theirs) == 0 || (mine.min(theirs) as f32) < SIMILAR * mine.max(theirs) as f32 {
            return None;
        }
        let (mut at, mut there, mut shared) = (0, 0, 0_usize);
        while at < mine && there < theirs {
            match self.0[at].cmp(&other.0[there]) {
                std::cmp::Ordering::Less => at += 1,
                std::cmp::Ordering::Greater => there += 1,
                std::cmp::Ordering::Equal => {
                    shared += 1;
                    at += 1;
                    there += 1;
                }
            }
        }
        let score = shared as f32 / (mine + theirs - shared) as f32;
        (score >= SIMILAR).then_some(score)
    }
}
