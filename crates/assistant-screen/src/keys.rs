//! Key chords ("Ctrl+Shift+T") for `ui_keys` / `input_keys`: parsing and the
//! denylist.

use std::fmt;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Key {
    Char(char),
    F(u8),
    Enter,
    Tab,
    Escape,
    Space,
    Backspace,
    Delete,
    Insert,
    Home,
    End,
    PageUp,
    PageDown,
    Up,
    Down,
    Left,
    Right,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Hash)]
pub struct Mods {
    pub ctrl: bool,
    pub alt: bool,
    pub shift: bool,
    pub win: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct KeyCombo {
    pub mods: Mods,
    pub key: Key,
}

impl KeyCombo {
    pub fn parse(s: &str) -> Result<Self, String> {
        let mut mods = Mods::default();
        let mut key = None;
        let parts: Vec<&str> = s.split('+').map(str::trim).collect();
        if parts.iter().any(|p| p.is_empty()) && s.trim() != "+" {
            return Err(format!("bad key combo '{s}'"));
        }
        for p in parts {
            let l = p.to_ascii_lowercase();
            match l.as_str() {
                "ctrl" | "control" => mods.ctrl = true,
                "alt" | "menu" => mods.alt = true,
                "shift" => mods.shift = true,
                "win" | "windows" | "meta" | "super" | "cmd" => mods.win = true,
                _ => {
                    if key.is_some() {
                        return Err(format!("'{s}' has more than one non-modifier key"));
                    }
                    key = Some(parse_key(&l).ok_or_else(|| format!("unknown key '{p}' in '{s}'"))?);
                }
            }
        }
        let key = key.ok_or_else(|| format!("'{s}' has no key, only modifiers"))?;
        Ok(Self { mods, key })
    }

    pub fn is(&self, other: &str) -> bool {
        KeyCombo::parse(other).is_ok_and(|o| o == *self)
    }

    /// Enter or Ctrl+Enter (sends a message in most chat/mail composers).
    pub fn is_submit(&self) -> bool {
        self.key == Key::Enter && !self.mods.alt && !self.mods.win && !self.mods.shift
    }
}

fn parse_key(l: &str) -> Option<Key> {
    Some(match l {
        "enter" | "return" => Key::Enter,
        "tab" => Key::Tab,
        "esc" | "escape" => Key::Escape,
        "space" | "spacebar" => Key::Space,
        "backspace" | "back" => Key::Backspace,
        "delete" | "del" => Key::Delete,
        "insert" | "ins" => Key::Insert,
        "home" => Key::Home,
        "end" => Key::End,
        "pageup" | "pgup" => Key::PageUp,
        "pagedown" | "pgdn" => Key::PageDown,
        "up" | "arrowup" => Key::Up,
        "down" | "arrowdown" => Key::Down,
        "left" | "arrowleft" => Key::Left,
        "right" | "arrowright" => Key::Right,
        _ => {
            if let Some(n) = l.strip_prefix('f')
                && let Ok(n) = n.parse::<u8>()
                && (1..=24).contains(&n)
            {
                return Some(Key::F(n));
            }
            let mut cs = l.chars();
            match (cs.next(), cs.next()) {
                (Some(c), None) if c.is_ascii_alphanumeric() || ",.;/[]\\'`-=".contains(c) => {
                    Key::Char(c.to_ascii_uppercase())
                }
                _ => return None,
            }
        }
    })
}

impl fmt::Display for KeyCombo {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let m = self.mods;
        for (on, name) in [
            (m.ctrl, "Ctrl"),
            (m.alt, "Alt"),
            (m.shift, "Shift"),
            (m.win, "Win"),
        ] {
            if on {
                write!(f, "{name}+")?;
            }
        }
        match self.key {
            Key::Char(c) => write!(f, "{c}"),
            Key::F(n) => write!(f, "F{n}"),
            k => write!(f, "{k:?}"),
        }
    }
}

/// What the denylist says about a chord.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum KeyVerdict {
    Ok,
    /// Allowed only with approval.
    NeedsApproval(String),
    /// Never sent.
    Refused(String),
}

pub fn check(c: &KeyCombo) -> KeyVerdict {
    let m = c.mods;
    if m.win && c.key == Key::Char('L') {
        return KeyVerdict::Refused("Win+L locks the PC".into());
    }
    if m.ctrl && m.alt && c.key == Key::Delete {
        return KeyVerdict::Refused("Ctrl+Alt+Del can't be sent by apps".into());
    }
    if m.alt && c.key == Key::F(4) {
        return KeyVerdict::NeedsApproval("Alt+F4 closes the window".into());
    }
    if m.win {
        return KeyVerdict::NeedsApproval(format!("{c} is a system-wide shortcut"));
    }
    if m.ctrl && m.shift && c.key == Key::Escape {
        return KeyVerdict::NeedsApproval("Ctrl+Shift+Esc opens Task Manager".into());
    }
    KeyVerdict::Ok
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse_and_display() {
        let c = KeyCombo::parse("ctrl+shift+t").unwrap();
        assert_eq!(c.to_string(), "Ctrl+Shift+T");
        assert_eq!(KeyCombo::parse("Enter").unwrap().key, Key::Enter);
        assert_eq!(KeyCombo::parse("Alt+F4").unwrap().key, Key::F(4));
        assert!(KeyCombo::parse("Ctrl+").is_err());
        assert!(KeyCombo::parse("Ctrl+A+B").is_err());
        assert!(KeyCombo::parse("Ctrl").is_err());
        assert!(KeyCombo::parse("Hyper+X").is_err());
        assert!(KeyCombo::parse("Ctrl+Enter").unwrap().is_submit());
        assert!(!KeyCombo::parse("Shift+Enter").unwrap().is_submit());
        assert!(KeyCombo::parse("control+a").unwrap().is("Ctrl+A"));
    }

    #[test]
    fn denylist() {
        let v = |s: &str| check(&KeyCombo::parse(s).unwrap());
        assert!(matches!(v("Win+L"), KeyVerdict::Refused(_)));
        assert!(matches!(v("Ctrl+Alt+Delete"), KeyVerdict::Refused(_)));
        assert!(matches!(v("Alt+F4"), KeyVerdict::NeedsApproval(_)));
        assert!(matches!(v("Win+R"), KeyVerdict::NeedsApproval(_)));
        assert_eq!(v("Ctrl+S"), KeyVerdict::Ok);
        assert_eq!(v("Tab"), KeyVerdict::Ok);
    }
}
