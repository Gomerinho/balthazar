//! The name a person calls an instrument by, from the one its broker registered it under:
//! "ALPHABET INC-CL C" reads "Alphabet". For display only: the stored name stays the broker's,
//! which imports and receipts match on.

use std::sync::LazyLock;

use regex::Regex;
use unicode_normalization::UnicodeNormalization;

/// Companies whose registered name no rule turns into their everyday one: the whole name once its
/// legal form is off, in upper case, without accents, punctuation read as a space. Never a prefix:
/// a listed subsidiary starts with its parent's name.
const KNOWN: &[(&str, &str)] = &[
    ("ADVANCED MICRO DEVICES", "AMD"),
    ("AMAZON COM", "Amazon"),
    ("ASML", "ASML"),
    ("ESSILORLUXOTTICA", "EssilorLuxottica"),
    ("HERMES INTERNATIONAL", "Hermès"),
    ("HERMES INTL", "Hermès"),
    ("INTERNATIONAL BUSINESS MACHINES", "IBM"),
    ("INTL BUSINESS MACHINES", "IBM"),
    ("JPMORGAN CHASE", "JPMorgan Chase"),
    ("L OREAL", "L'Oréal"),
    ("LVMH", "LVMH"),
    ("LVMH MOET HENNESSY", "LVMH"),
    ("LVMH MOET HENNESSY LOUIS VUITTON", "LVMH"),
    ("MCDONALD S", "McDonald's"),
    ("META PLATFORMS", "Meta"),
    ("NEWS", "News Corp"),
    ("PAYPAL", "PayPal"),
    ("SPACE EXPLORATION TECH", "SpaceX"),
    ("SPACE EXPLORATION TECHNOLOGIES", "SpaceX"),
    ("STMICROELECTRONICS", "STMicroelectronics"),
    ("TAIWAN SEMICONDUCTOR", "TSMC"),
    ("TAIWAN SEMICONDUCTOR MANUFACTURING", "TSMC"),
    ("TOTALENERGIES", "TotalEnergies"),
];

/// Words written the same way whatever the name around them.
const WORDS: &[(&str, &str)] = &[
    ("ISHARES", "iShares"),
    ("XTRACKERS", "Xtrackers"),
    ("SPDR", "SPDR"),
    ("FRK", "Franklin"),
    ("JAP", "Japan"),
    ("EX", "ex"),
    ("AND", "and"),
    ("OF", "of"),
    ("DE", "de"),
    ("DU", "du"),
    ("DES", "des"),
    ("ET", "et"),
];

/// Acronyms with a vowel; one of up to four letters without any (MSCI has one, FTSE too) is
/// recognised on its own.
const ACRONYMS: &[&str] = &[
    "AC", "ACC", "ACWI", "ADR", "AI", "AXA", "CAC", "DAX", "DIST", "EM", "EMU", "EP", "ESG", "ETC",
    "ETF", "ETN", "EU", "EUR", "FTSE", "IBM", "IMI", "ING", "IT", "JPY", "MSCI", "PAB", "PEA",
    "REIT", "SAP", "SRI", "UBS", "UCITS", "UK", "US", "USA", "USD",
];

static FUND: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?i)\b(ETF|ETC|ETN|ETP|UCITS|MSCI|FTSE|STOXX|INDEX|FUND|FCP|SICAV|OPCVM|PEA|ISHARES|XTRACKERS)\b|S&P")
        .expect("regex")
});

/// One legal form, share class or article at the end of a company's name.
static SUFFIX: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(
        r"(?ix)
        [\s,\-/(&]+
        (?: CL(?:ASS|\.)?\s*[A-Z] | (?:COMMON|ORDINARY)\s+(?:STOCK|SHARES?) | SHARES? | SHS | ORD | (?:SP(?:ON(?:SORED)?)?\s+)?ADR
          | INC | CORP | CORPORATION | CO | COMPANY | LTD | LIMITED | PLC | LLC | S\.?A | SE | N\.?V | AG
          | S\.?P\.?A | AB | ASA | OYJ | HOLDINGS? | THE )
        \.?\)?$",
    )
    .expect("regex")
});

static UCITS: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?i)\s+UCITS\b").expect("regex"));

/// The display name of a share or a fund. A name written in mixed case keeps its case, and a name
/// that is only its ticker is left alone.
pub fn display_name(name: &str, ticker: &str) -> String {
    let name = name.split_whitespace().collect::<Vec<_>>().join(" ");
    if name.is_empty() || name.eq_ignore_ascii_case(ticker.trim()) {
        return name;
    }
    let shouted = !name.chars().any(char::is_lowercase);
    if FUND.is_match(&name) {
        let short = UCITS.replace_all(&name, "");
        let short = match short.strip_prefix("X ").filter(|_| shouted) {
            Some(rest) => format!("Xtrackers {rest}"),
            None => short.into_owned(),
        };
        return if shouted { spoken(&short) } else { short };
    }
    let mut short = name.as_str();
    while let Some(suffix) = SUFFIX.find(short) {
        let rest = short[..suffix.start()].trim_end_matches([' ', ',', '-', '/', '&', '(']);
        // "A CORP" and the like: a name is never cut down to nothing.
        if rest.chars().filter(|c| c.is_alphanumeric()).count() < 2 {
            break;
        }
        short = rest;
    }
    if let Some(known) = known(short) {
        return known.to_owned();
    }
    if shouted {
        spoken(short)
    } else {
        short.to_owned()
    }
}

/// `display_name` of a name that may be missing.
pub fn display_name_of(name: Option<&str>, ticker: &str) -> Option<String> {
    name.map(|name| display_name(name, ticker))
}

fn known(name: &str) -> Option<&'static str> {
    let plain: String = name
        .nfd()
        .filter(|c| !unicode_normalization::char::is_combining_mark(*c))
        .map(|c| if c.is_alphanumeric() { c } else { ' ' })
        .collect();
    let plain = plain.to_uppercase();
    let plain = plain.split_whitespace().collect::<Vec<_>>().join(" ");
    KNOWN
        .iter()
        .find(|(company, _)| *company == plain)
        .map(|(_, known)| *known)
}

/// An all-capitals name in the case it is read in.
fn spoken(name: &str) -> String {
    let single_word = !name.contains(' ');
    let words: Vec<String> = name
        .split(' ')
        .enumerate()
        .map(|(i, word)| {
            if single_word && word.chars().count() <= 3 {
                return word.to_owned();
            }
            word.split_inclusive(['-', '/', '.', '&', '\''])
                .map(|part| spoken_part(part, i == 0))
                .collect()
        })
        .collect();
    words.join(" ")
}

fn spoken_part(part: &str, first: bool) -> String {
    let letters = part.trim_matches(|c: char| !c.is_alphanumeric());
    let written = WORDS.iter().find(|(word, _)| *word == letters);
    if let Some((word, written)) = written
        && !(first && written.chars().all(char::is_lowercase))
    {
        return part.replacen(word, written, 1);
    }
    let vowel = |c: char| "AEIOUYÀÂÄÉÈÊËÎÏÔÖÙÛÜ".contains(c);
    if ACRONYMS.contains(&letters)
        || letters.chars().any(|c| c.is_ascii_digit())
        || letters.chars().count() == 1
        || (letters.chars().count() <= 4 && !letters.chars().any(vowel))
    {
        return part.to_owned();
    }
    // The first letter stays a capital, whatever punctuation comes before it.
    let after_capital = part
        .char_indices()
        .find(|(_, c)| c.is_alphanumeric())
        .map_or(0, |(at, c)| at + c.len_utf8());
    let (start, rest) = part.split_at(after_capital);
    format!("{start}{}", rest.to_lowercase())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_registered_name_reads_as_people_say_it() {
        for (registered, read) in [
            ("ALPHABET INC-CL C", "Alphabet"),
            ("VISA INC-CLASS A SHARES", "Visa"),
            ("AMAZON.COM INC", "Amazon"),
            ("SPACE EXPLORATION TECH CORP", "SpaceX"),
            ("WALMART INC", "Walmart"),
            ("WASTE MANAGEMENT INC", "Waste Management"),
            ("COCA-COLA CO/THE", "Coca-Cola"),
            ("SCHNEIDER ELECTRIC", "Schneider Electric"),
            ("ASML HOLDING", "ASML"),
            ("HERMES INTL", "Hermès"),
            ("AIR LIQUIDE", "Air Liquide"),
            ("TOTALENERGIES SE", "TotalEnergies"),
            ("ELI LILLY & CO", "Eli Lilly"),
            ("BERKSHIRE HATHAWAY INC-CL B", "Berkshire Hathaway"),
            ("JOHNSON & JOHNSON", "Johnson & Johnson"),
            ("BNP PARIBAS", "BNP Paribas"),
            ("SAP SE", "SAP"),
            ("AXA SA", "AXA"),
            ("LVMH MOET HENNESSY LOUIS VUITTON SE", "LVMH"),
            ("TAIWAN SEMICONDUCTOR-SP ADR", "TSMC"),
            ("TOTALENERGIES EP GABON", "Totalenergies EP Gabon"),
            ("NEWS CORP", "News Corp"),
            ("Hermès International", "Hermès"),
            ("Apple Inc.", "Apple"),
            ("Alphabet Inc. Class A", "Alphabet"),
        ] {
            assert_eq!(display_name(registered, "TICK"), read, "{registered}");
        }
    }

    #[test]
    fn a_fund_keeps_its_index_and_its_share_class() {
        for (registered, read) in [
            ("X MSCI WORLD ENERGY 1C", "Xtrackers MSCI World Energy 1C"),
            ("ISHARES PHYSICAL GOLD ETC", "iShares Physical Gold ETC"),
            ("FRK FTSE CHINA UCITS ETF", "Franklin FTSE China ETF"),
            (
                "HSBC MSCI AC FAR EAST EX JAP",
                "HSBC MSCI AC Far East ex Japan",
            ),
            ("AXA PEA Régularité C", "AXA PEA Régularité C"),
            (
                "Amundi MSCI World UCITS ETF - EUR (C)",
                "Amundi MSCI World ETF - EUR (C)",
            ),
        ] {
            assert_eq!(display_name(registered, "TICK"), read, "{registered}");
        }
    }

    #[test]
    fn a_name_is_never_emptied_nor_a_ticker_rewritten() {
        assert_eq!(display_name("AAPL", "aapl"), "AAPL");
        assert_eq!(display_name("A CORP", "X"), "A Corp");
        assert_eq!(display_name("  ", "X"), "");
        assert_eq!(display_name("Livret Avenir", "X"), "Livret Avenir");
    }
}
