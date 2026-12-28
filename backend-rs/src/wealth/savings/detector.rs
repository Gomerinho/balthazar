//! NameBasedSavingsBookDetector: suggests a savings product from an account name.

use rust_decimal::Decimal;

use super::model::{RegulatedRates, SavingsProduct};

/// SavingsBookSuggestion.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Suggestion {
    pub product: SavingsProduct,
    /// None for COMMERCIAL, whose rate the user supplies.
    pub default_annual_rate: Option<Decimal>,
    pub uncertain: bool,
}

/// Upper case without diacritics, as Normalizer NFD then stripping combining marks does for
/// the Latin letters account names are written in.
pub fn normalise(name: &str) -> String {
    name.chars()
        .filter(|c| !('\u{0300}'..='\u{036F}').contains(c))
        .map(fold)
        .flat_map(char::to_uppercase)
        .collect()
}

fn fold(c: char) -> char {
    match c {
        'à' | 'á' | 'â' | 'ã' | 'ä' | 'å' | 'ā' | 'ă' | 'ą' => 'a',
        'À' | 'Á' | 'Â' | 'Ã' | 'Ä' | 'Å' | 'Ā' | 'Ă' | 'Ą' => 'A',
        'ç' | 'ć' | 'ĉ' | 'ċ' | 'č' => 'c',
        'Ç' | 'Ć' | 'Ĉ' | 'Ċ' | 'Č' => 'C',
        'ď' => 'd',
        'Ď' => 'D',
        'è' | 'é' | 'ê' | 'ë' | 'ē' | 'ĕ' | 'ė' | 'ę' | 'ě' => 'e',
        'È' | 'É' | 'Ê' | 'Ë' | 'Ē' | 'Ĕ' | 'Ė' | 'Ę' | 'Ě' => 'E',
        'ĝ' | 'ğ' | 'ġ' | 'ģ' => 'g',
        'Ĝ' | 'Ğ' | 'Ġ' | 'Ģ' => 'G',
        'ĥ' => 'h',
        'Ĥ' => 'H',
        'ì' | 'í' | 'î' | 'ï' | 'ĩ' | 'ī' | 'ĭ' | 'į' => 'i',
        'Ì' | 'Í' | 'Î' | 'Ï' | 'Ĩ' | 'Ī' | 'Ĭ' | 'Į' | 'İ' => 'I',
        'ĵ' => 'j',
        'Ĵ' => 'J',
        'ķ' => 'k',
        'Ķ' => 'K',
        'ĺ' | 'ļ' | 'ľ' => 'l',
        'Ĺ' | 'Ļ' | 'Ľ' => 'L',
        'ñ' | 'ń' | 'ņ' | 'ň' => 'n',
        'Ñ' | 'Ń' | 'Ņ' | 'Ň' => 'N',
        'ò' | 'ó' | 'ô' | 'õ' | 'ö' | 'ō' | 'ŏ' | 'ő' => 'o',
        'Ò' | 'Ó' | 'Ô' | 'Õ' | 'Ö' | 'Ō' | 'Ŏ' | 'Ő' => 'O',
        'ŕ' | 'ŗ' | 'ř' => 'r',
        'Ŕ' | 'Ŗ' | 'Ř' => 'R',
        'ś' | 'ŝ' | 'ş' | 'š' => 's',
        'Ś' | 'Ŝ' | 'Ş' | 'Š' => 'S',
        'ţ' | 'ť' => 't',
        'Ţ' | 'Ť' => 'T',
        'ù' | 'ú' | 'û' | 'ü' | 'ũ' | 'ū' | 'ŭ' | 'ů' | 'ű' | 'ų' => 'u',
        'Ù' | 'Ú' | 'Û' | 'Ü' | 'Ũ' | 'Ū' | 'Ŭ' | 'Ů' | 'Ű' | 'Ų' => 'U',
        'ŵ' => 'w',
        'Ŵ' => 'W',
        'ý' | 'ÿ' | 'ŷ' => 'y',
        'Ý' | 'Ÿ' | 'Ŷ' => 'Y',
        'ź' | 'ż' | 'ž' => 'z',
        'Ź' | 'Ż' | 'Ž' => 'Z',
        other => other,
    }
}

/// A multi-word token by plain containment; a single word only where it stands alone, so
/// "LEP" does not match "TELEPORT".
fn contains_token(normalised: &str, token: &str) -> bool {
    if token.contains(' ') || token.contains('_') {
        return normalised.contains(token);
    }
    let chars: Vec<char> = normalised.chars().collect();
    let token: Vec<char> = token.chars().collect();
    (0..=chars.len().saturating_sub(token.len()))
        .filter(|&i| chars.len() >= token.len() && chars[i..i + token.len()] == token[..])
        .any(|i| {
            let before = i == 0 || !chars[i - 1].is_alphanumeric();
            let after = i + token.len() >= chars.len() || !chars[i + token.len()].is_alphanumeric();
            before && after
        })
}

/// Rules from the most specific to the generic livret.
pub fn suggest(account_name: Option<&str>) -> Option<Suggestion> {
    let name = account_name.filter(|n| !n.trim().is_empty())?;
    let n = normalise(name);
    let certain = |product, rate: &str| {
        Some(Suggestion {
            product,
            default_annual_rate: Some(rate.parse().expect("a rate literal")),
            uncertain: false,
        })
    };
    if contains_token(&n, "LIVRET A") || contains_token(&n, "LIVRET_A") {
        return certain(SavingsProduct::LivretA, RegulatedRates::LIVRET_A);
    }
    if contains_token(&n, "LDDS")
        || contains_token(&n, "LDD")
        || n.contains("DEVELOPPEMENT DURABLE")
    {
        return certain(SavingsProduct::Ldds, RegulatedRates::LDDS);
    }
    if contains_token(&n, "LEP") || n.contains("EPARGNE POPULAIRE") {
        return certain(SavingsProduct::Lep, RegulatedRates::LEP);
    }
    if n.contains("LIVRET") || contains_token(&n, "CSL") || n.contains("COMPTE SUR LIVRET") {
        return Some(Suggestion {
            product: SavingsProduct::Commercial,
            default_annual_rate: None,
            uncertain: true,
        });
    }
    None
}
