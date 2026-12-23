//! Names of keys, as models and people write them, for WebDriver and the Chrome DevTools
//! Protocol.

/// A key that is not a character: its DOM name, WebDriver's code point for it, its
/// Windows virtual-key code, and the text it types.
struct Named(&'static str, char, u32, &'static str);

const NAMED: &[Named] = &[
    Named("Enter", '\u{E007}', 13, "\r"),
    Named("Tab", '\u{E004}', 9, "\t"),
    Named("Escape", '\u{E00C}', 27, ""),
    Named("Backspace", '\u{E003}', 8, ""),
    Named("Delete", '\u{E017}', 46, ""),
    Named("Insert", '\u{E016}', 45, ""),
    Named("Home", '\u{E011}', 36, ""),
    Named("End", '\u{E010}', 35, ""),
    Named("PageUp", '\u{E00E}', 33, ""),
    Named("PageDown", '\u{E00F}', 34, ""),
    Named("ArrowLeft", '\u{E012}', 37, ""),
    Named("ArrowUp", '\u{E013}', 38, ""),
    Named("ArrowRight", '\u{E014}', 39, ""),
    Named("ArrowDown", '\u{E015}', 40, ""),
    Named("F1", '\u{E031}', 112, ""),
    Named("F2", '\u{E032}', 113, ""),
    Named("F3", '\u{E033}', 114, ""),
    Named("F4", '\u{E034}', 115, ""),
    Named("F5", '\u{E035}', 116, ""),
    Named("F6", '\u{E036}', 117, ""),
    Named("F7", '\u{E037}', 118, ""),
    Named("F8", '\u{E038}', 119, ""),
    Named("F9", '\u{E039}', 120, ""),
    Named("F10", '\u{E03A}', 121, ""),
    Named("F11", '\u{E03B}', 122, ""),
    Named("F12", '\u{E03C}', 123, ""),
    Named("Shift", '\u{E008}', 16, ""),
    Named("Control", '\u{E009}', 17, ""),
    Named("Alt", '\u{E00A}', 18, ""),
    Named("Meta", '\u{E03D}', 91, ""),
];

/// Other names for them, lower-case.
const ALIASES: &[(&str, &str)] = &[
    ("return", "Enter"),
    ("\n", "Enter"),
    ("\r", "Enter"),
    ("\t", "Tab"),
    ("esc", "Escape"),
    ("del", "Delete"),
    ("ins", "Insert"),
    ("page_up", "PageUp"),
    ("pgup", "PageUp"),
    ("page_down", "PageDown"),
    ("pgdn", "PageDown"),
    ("left", "ArrowLeft"),
    ("up", "ArrowUp"),
    ("right", "ArrowRight"),
    ("down", "ArrowDown"),
    ("ctrl", "Control"),
    ("option", "Alt"),
    ("cmd", "Meta"),
    ("command", "Meta"),
    ("super", "Meta"),
    ("win", "Meta"),
];

/// One key.
#[derive(Debug, Clone, PartialEq)]
pub struct Key {
    /// Its DOM name: "Enter", "a".
    pub name: String,
    /// What WebDriver calls it.
    pub webdriver: String,
    /// Its Windows virtual-key code, which the DevTools protocol wants; 0 for none.
    pub code: u32,
    /// What it types.
    pub text: String,
}

pub fn key(name: &str) -> Option<Key> {
    let lower = name.to_ascii_lowercase();
    if lower == "space" {
        return key(" ");
    }
    let full = ALIASES.iter().find(|a| a.0 == lower).map_or(name, |a| a.1);
    if let Some(Named(n, wd, code, text)) = NAMED.iter().find(|n| n.0.eq_ignore_ascii_case(full)) {
        return Some(Key { name: n.to_string(), webdriver: wd.to_string(), code: *code, text: text.to_string() });
    }
    let mut chars = name.chars();
    let c = chars.next()?;
    if chars.next().is_some() {
        return None;
    }
    let code = if c.is_ascii_alphanumeric() || c == ' ' { c.to_ascii_uppercase() as u32 } else { 0 };
    Some(Key { name: c.to_string(), webdriver: c.to_string(), code, text: c.to_string() })
}

/// The modifier keys in `Control+Shift`.
pub fn modifiers(s: &str) -> Result<Vec<Key>, String> {
    s.split('+')
        .map(str::trim)
        .filter(|p| !p.is_empty())
        .map(|p| {
            key(p)
                .filter(|k| bit(k) != 0)
                .ok_or_else(|| format!("{p:?} is not a modifier key; use Control, Shift, Alt or Meta"))
        })
        .collect()
}

/// A combination such as `Control+a`: the modifiers, then the key.
pub fn chord(s: &str) -> Result<(Vec<Key>, Key), String> {
    let bad = |k: &str| {
        format!("unknown key {k:?}; use names like Enter, Tab, Escape, ArrowDown, PageDown, F5, one character, or a combination like Control+a")
    };
    // "+" itself, alone or last: "Control++".
    let (mods, last) = match s.strip_suffix('+') {
        Some(rest) => (rest.strip_suffix('+').unwrap_or(rest), "+"),
        None => s.rsplit_once('+').unwrap_or(("", s)),
    };
    let last = if last.trim().is_empty() { last } else { last.trim() };
    let mut k = key(last).ok_or_else(|| bad(s))?;
    let mods = modifiers(mods)?;
    if !mods.is_empty() && k.name.chars().count() == 1 {
        // The key is the same with any case; Shift makes the letter.
        k.webdriver = k.webdriver.to_lowercase();
        k.name = k.webdriver.clone();
        if mods.iter().any(|m| m.name == "Shift") {
            k.name = k.name.to_uppercase();
        }
        k.text = k.name.clone();
    }
    // With Control or the like held, a letter is a command and types nothing.
    if mods.iter().any(|m| m.name != "Shift") {
        k.text.clear();
    }
    Ok((mods, k))
}

/// The key's bit in the DevTools protocol's `modifiers`.
pub fn bit(k: &Key) -> u32 {
    match k.name.as_str() {
        "Alt" => 1,
        "Control" => 2,
        "Meta" => 4,
        "Shift" => 8,
        _ => 0,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_and_combinations() {
        assert_eq!(key("esc").unwrap().name, "Escape");
        assert_eq!(key("Return").unwrap().webdriver, "\u{E007}");
        assert_eq!(key("space").unwrap().text, " ");
        assert_eq!(key("안").unwrap().webdriver, "안");
        assert!(key("Entr").is_none());
        let (m, k) = chord("ctrl+shift+K").unwrap();
        assert_eq!(m.iter().map(|m| m.name.as_str()).collect::<Vec<_>>(), ["Control", "Shift"]);
        assert_eq!((k.name.as_str(), k.webdriver.as_str(), k.text.as_str()), ("K", "k", ""));
        assert_eq!(chord("Shift+a").unwrap().1.text, "A");
        assert_eq!(chord("Control+A").unwrap().1.name, "a");
        assert_eq!(chord("Shift+Tab").unwrap().1.name, "Tab");
        assert_eq!(chord("+").unwrap().1.name, "+");
        assert_eq!(chord("Control++").unwrap().1.name, "+");
        assert_eq!(chord(" ").unwrap().1.text, " ");
        assert!(chord("a+b").is_err());
        assert!(modifiers("Control+Enter").is_err());
    }
}
