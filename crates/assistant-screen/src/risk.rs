//! Risk classifier for screen actions (plan §8.2). Portable and table-tested.
//!
//! The classifier looks at the *real* element (role, name, automation id from
//! the snapshot cache) and the window, never at the model's description of it,
//! so text on a web page can't talk its way past an approval.

use crate::keys::{KeyCombo, KeyVerdict, check};
use assistant_core::policy::Risk;
use assistant_core::screen::{ControlKind, TargetWindow, UiNode};

/// The kind of action being classified.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ActionKind<'a> {
    Click,
    SetText {
        text: &'a str,
    },
    Toggle {
        on: bool,
    },
    Select {
        option: &'a str,
    },
    Expand,
    Scroll,
    Focus,
    Keys {
        combo: &'a str,
    },
    /// Raw mouse/keyboard (pixel fallback).
    Pixel,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Verdict {
    Allow { risk: Risk, reason: String },
    Refuse(String),
}

impl Verdict {
    fn allow(risk: Risk, reason: impl Into<String>) -> Self {
        Verdict::Allow {
            risk,
            reason: reason.into(),
        }
    }
    pub fn risk(&self) -> Option<Risk> {
        match self {
            Verdict::Allow { risk, .. } => Some(*risk),
            Verdict::Refuse(_) => None,
        }
    }
}

/// Words that make a click consequential. Matched on word boundaries,
/// case-insensitively, in the element's name and automation id.
const DANGER_EN: &[&str] = &[
    "send",
    "submit",
    "post",
    "publish",
    "reply all",
    "delete",
    "remove",
    "erase",
    "discard",
    "uninstall",
    "format drive",
    "format disk",
    "reset",
    "buy",
    "purchase",
    "pay",
    "checkout",
    "check out",
    "place order",
    "order now",
    "subscribe",
    "unsubscribe",
    "confirm",
    "transfer",
    "withdraw",
    "sign out",
    "log out",
    "logout",
    "signout",
    "accept",
    "agree",
    "allow",
    "grant",
    "install",
    "share",
    "invite",
    "merge",
    "deploy",
    "approve",
    "empty trash",
    "empty recycle bin",
    "factory reset",
    "wipe",
    "close account",
    "deactivate",
    "donate",
    "book now",
    "tweet",
    "upload",
    "forward",
];
/// Hindi, Spanish, French, German (common UI verbs). Matched as substrings for
/// non-Latin scripts, on word boundaries otherwise.
const DANGER_INTL: &[&str] = &[
    // hi
    "भेजें",
    "भेजना",
    "हटाएं",
    "हटाएँ",
    "मिटाएं",
    "भुगतान",
    "खरीदें",
    "सबमिट",
    "पुष्टि",
    "स्वीकार",
    "साझा",
    "इंस्टॉल",
    // es
    "enviar",
    "eliminar",
    "borrar",
    "comprar",
    "pagar",
    "confirmar",
    "aceptar",
    "publicar",
    "compartir",
    "instalar",
    "desinstalar",
    "suscribirse",
    "cerrar sesión",
    // fr
    "envoyer",
    "supprimer",
    "effacer",
    "acheter",
    "payer",
    "confirmer",
    "accepter",
    "publier",
    "partager",
    "installer",
    "désinstaller",
    "s'abonner",
    "se déconnecter",
    "valider",
    // de
    "senden",
    "absenden",
    "löschen",
    "entfernen",
    "kaufen",
    "bezahlen",
    "bestätigen",
    "akzeptieren",
    "veröffentlichen",
    "teilen",
    "installieren",
    "deinstallieren",
    "abonnieren",
    "abmelden",
    "zahlungspflichtig bestellen",
];
/// Field names where typing is sensitive.
const SENSITIVE_FIELDS: &[&str] = &[
    "card",
    "card number",
    "credit card",
    "cvv",
    "cvc",
    "security code",
    "iban",
    "swift",
    "account number",
    "routing number",
    "ifsc",
    "ssn",
    "social security",
    "aadhaar",
    "aadhar",
    "pan",
    "passport",
    "upi pin",
    "pin",
    "otp",
    "one-time code",
    "verification code",
    "tarjeta",
    "numéro de carte",
    "kartennummer",
];
/// Processes whose Enter key sends a message.
const CHAT_APPS: &[&str] = &[
    "outlook.exe",
    "olk.exe",
    "hxoutlook.exe",
    "teams.exe",
    "ms-teams.exe",
    "slack.exe",
    "discord.exe",
    "whatsapp.exe",
    "whatsapp.root.exe",
    "telegram.exe",
    "signal.exe",
    "thunderbird.exe",
    "skype.exe",
    "zoom.exe",
    "messenger.exe",
];
/// Browser tab titles/URLs that indicate a chat or mail app.
const CHAT_SITES: &[&str] = &[
    "gmail",
    "mail.google",
    "outlook.live",
    "outlook.office",
    "web.whatsapp",
    "whatsapp",
    "slack",
    "discord",
    "teams.microsoft",
    "messenger",
    "telegram",
    "linkedin.com/messaging",
    "x.com/messages",
    "twitter.com/messages",
    "instagram.com/direct",
    "proton.me/mail",
    "yahoo mail",
    "mail.yahoo",
];

/// Split camelCase / snake_case / kebab-case ids into lowercase words.
fn words_of(s: &str) -> String {
    let mut out = String::new();
    let mut prev_lower = false;
    for c in s.chars() {
        if c.is_uppercase() && prev_lower {
            out.push(' ');
        }
        if c == '_' || c == '-' || c == '.' {
            out.push(' ');
            prev_lower = false;
            continue;
        }
        prev_lower = c.is_lowercase() || c.is_ascii_digit();
        out.extend(c.to_lowercase());
    }
    out
}

/// Does `hay` contain `needle` on word boundaries (or as a substring for
/// non-Latin needles)?
fn has_word(hay: &str, needle: &str) -> bool {
    if !needle.is_ascii() && !needle.chars().any(|c| c.is_ascii_alphabetic()) {
        return hay.contains(needle);
    }
    let mut from = 0;
    while let Some(i) = hay[from..].find(needle) {
        let start = from + i;
        let end = start + needle.len();
        let before_ok = hay[..start]
            .chars()
            .next_back()
            .is_none_or(|c| !c.is_alphanumeric());
        let after_ok = hay[end..]
            .chars()
            .next()
            .is_none_or(|c| !c.is_alphanumeric());
        if before_ok && after_ok {
            return true;
        }
        from = start + needle.len().max(1);
        while !hay.is_char_boundary(from) {
            from += 1;
        }
    }
    false
}

/// The first dangerous keyword in the element's name or automation id.
pub fn dangerous_word(n: &UiNode) -> Option<&'static str> {
    let name = n.name.to_lowercase();
    let id = n.automation_id.as_deref().map(words_of).unwrap_or_default();
    DANGER_EN
        .iter()
        .chain(DANGER_INTL)
        .find(|w| has_word(&name, w) || has_word(&id, w))
        .copied()
}

fn sensitive_field(n: &UiNode) -> Option<&'static str> {
    let name = n.name.to_lowercase();
    let id = n.automation_id.as_deref().map(words_of).unwrap_or_default();
    SENSITIVE_FIELDS
        .iter()
        .find(|w| has_word(&name, w) || has_word(&id, w))
        .copied()
}

/// Is the focused element a message composer in a chat/mail app?
pub fn is_composer(focused: Option<&UiNode>, w: &TargetWindow) -> bool {
    let editable =
        focused.is_none_or(|f| matches!(f.kind, ControlKind::Edit | ControlKind::Document));
    if !editable {
        return false;
    }
    let exe = w.process_name.to_lowercase();
    if CHAT_APPS.contains(&exe.as_str()) {
        return true;
    }
    if let assistant_core::screen::AppKind::Browser { url } = &w.app_kind {
        let hay = format!(
            "{} {}",
            w.title.to_lowercase(),
            url.as_deref().unwrap_or_default().to_lowercase()
        );
        return CHAT_SITES.iter().any(|s| hay.contains(s));
    }
    false
}

/// Classify an action on `node` (None for keys/pixels without an element) in
/// window `w`. `focused` is the focused element, for the Enter-in-composer rule.
pub fn classify(
    action: &ActionKind<'_>,
    node: Option<&UiNode>,
    focused: Option<&UiNode>,
    w: &TargetWindow,
) -> Verdict {
    if w.elevated {
        return Verdict::Refuse(
            "the window runs as administrator; WinAssist can't control it".into(),
        );
    }
    let label = node
        .map(|n| format!("{} \"{}\"", n.kind.label(), n.name))
        .unwrap_or_default();
    match action {
        ActionKind::Scroll | ActionKind::Focus => Verdict::allow(Risk::Safe, "no lasting change"),
        ActionKind::Pixel => Verdict::allow(
            Risk::Dangerous,
            "raw mouse/keyboard input can't be checked against a known element",
        ),
        ActionKind::Keys { combo } => {
            let c = match KeyCombo::parse(combo) {
                Ok(c) => c,
                Err(e) => return Verdict::Refuse(e),
            };
            match check(&c) {
                KeyVerdict::Refused(r) => return Verdict::Refuse(r),
                KeyVerdict::NeedsApproval(r) => return Verdict::allow(Risk::Dangerous, r),
                KeyVerdict::Ok => {}
            }
            if c.is_submit() && is_composer(focused, w) {
                return Verdict::allow(
                    Risk::Dangerous,
                    format!("{c} sends the message in {}", w.process_name),
                );
            }
            Verdict::allow(Risk::Normal, format!("press {c}"))
        }
        ActionKind::SetText { text } => {
            let Some(n) = node else {
                return Verdict::allow(Risk::Normal, "type text");
            };
            if n.is_password {
                return Verdict::Refuse("WinAssist never types into password fields".into());
            }
            if let Some(f) = sensitive_field(n) {
                return Verdict::allow(
                    Risk::Dangerous,
                    format!("{label} looks like a sensitive field ({f})"),
                );
            }
            if text.len() > 2000 {
                return Verdict::allow(
                    Risk::Dangerous,
                    format!("long text ({} chars) into {label}", text.len()),
                );
            }
            Verdict::allow(Risk::Normal, format!("type into {label}"))
        }
        ActionKind::Click
        | ActionKind::Toggle { .. }
        | ActionKind::Select { .. }
        | ActionKind::Expand => {
            let Some(n) = node else {
                return Verdict::allow(Risk::Dangerous, "unknown element");
            };
            if !n.enabled {
                return Verdict::Refuse(format!("{label} is disabled"));
            }
            if let Some(w) = dangerous_word(n) {
                return Verdict::allow(
                    Risk::Dangerous,
                    format!("{label} looks consequential (\"{w}\")"),
                );
            }
            if let ActionKind::Select { option } = action {
                let opt = UiNode::new(ControlKind::ListItem, *option);
                if let Some(w) = dangerous_word(&opt) {
                    return Verdict::allow(
                        Risk::Dangerous,
                        format!("option \"{option}\" looks consequential (\"{w}\")"),
                    );
                }
            }
            if matches!(action, ActionKind::Expand) {
                return Verdict::allow(Risk::Safe, format!("expand {label}"));
            }
            Verdict::allow(Risk::Normal, format!("operate {label}"))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use assistant_core::screen::AppKind;

    fn win(exe: &str) -> TargetWindow {
        TargetWindow {
            process_name: exe.into(),
            title: "Window".into(),
            ..Default::default()
        }
    }
    fn browser(title: &str, url: &str) -> TargetWindow {
        TargetWindow {
            process_name: "msedge.exe".into(),
            title: title.into(),
            app_kind: AppKind::Browser {
                url: Some(url.into()),
            },
            ..Default::default()
        }
    }
    fn el(kind: ControlKind, name: &str) -> UiNode {
        UiNode::new(kind, name)
    }
    fn click(name: &str) -> Option<Risk> {
        classify(
            &ActionKind::Click,
            Some(&el(ControlKind::Button, name)),
            None,
            &win("app.exe"),
        )
        .risk()
    }

    #[test]
    fn dangerous_clicks() {
        let d = Some(Risk::Dangerous);
        for name in [
            "Send",
            "Submit",
            "Post",
            "Publish",
            "Reply all",
            "Delete",
            "Delete account",
            "Remove",
            "Erase",
            "Discard",
            "Uninstall",
            "Format disk",
            "Reset PC",
            "Buy now",
            "Purchase",
            "Pay",
            "Proceed to checkout",
            "Place order",
            "Order now",
            "Subscribe",
            "Confirm",
            "Transfer",
            "Withdraw",
            "Sign out",
            "Log out",
            "Accept all",
            "I agree",
            "Allow",
            "Grant access",
            "Install",
            "Share",
            "Invite people",
            "Merge pull request",
            "Deploy",
            "Approve",
            "Empty Recycle Bin",
            "SEND",
            "Send now ▶",
            // multilingual
            "भेजें",
            "Enviar",
            "Eliminar",
            "Supprimer",
            "Envoyer",
            "Löschen",
            "Senden",
            "Jetzt kaufen",
            "Pagar ahora",
        ] {
            assert_eq!(click(name), d, "{name}");
        }
    }

    #[test]
    fn automation_ids_count() {
        let mut n = el(ControlKind::Button, "");
        n.automation_id = Some("sendButton".into());
        assert_eq!(
            classify(&ActionKind::Click, Some(&n), None, &win("a.exe")).risk(),
            Some(Risk::Dangerous)
        );
        n.automation_id = Some("btn_delete_item".into());
        assert_eq!(
            classify(&ActionKind::Click, Some(&n), None, &win("a.exe")).risk(),
            Some(Risk::Dangerous)
        );
        n.automation_id = Some("SenderName".into());
        assert_eq!(
            classify(&ActionKind::Click, Some(&n), None, &win("a.exe")).risk(),
            Some(Risk::Normal)
        );
    }

    #[test]
    fn false_positives_stay_normal() {
        let n = Some(Risk::Normal);
        for name in [
            "Sender",
            "Sent Items",
            "Removed items",
            "Deleted Items",
            "Formatting",
            "Payment history",
            "Postcode",
            "Shared with me",
            "Subscription details",
            "Installed apps",
            "Resetting tips",
            "Reply",
            "Bold",
            "Next",
            "Open",
            "Search",
            "Settings",
            "Inbox",
            "Drafts",
            "Allowance report",
            "Agreement.pdf",
            "Format Painter",
            "Confirmation number",
            "Sendai trip",
        ] {
            assert_eq!(click(name), n, "{name}");
        }
    }

    #[test]
    fn disabled_and_elevated_are_refused() {
        let mut b = el(ControlKind::Button, "OK");
        b.enabled = false;
        assert!(matches!(
            classify(&ActionKind::Click, Some(&b), None, &win("a.exe")),
            Verdict::Refuse(_)
        ));
        let mut w = win("Taskmgr.exe");
        w.elevated = true;
        assert!(matches!(
            classify(&ActionKind::Scroll, None, None, &w),
            Verdict::Refuse(_)
        ));
    }

    #[test]
    fn toggles_selects_expand() {
        let w = win("SystemSettings.exe");
        let t = el(ControlKind::Button, "Transparency effects");
        assert_eq!(
            classify(&ActionKind::Toggle { on: false }, Some(&t), None, &w).risk(),
            Some(Risk::Normal)
        );
        let t = el(ControlKind::Button, "Allow apps to access your location");
        assert_eq!(
            classify(&ActionKind::Toggle { on: true }, Some(&t), None, &w).risk(),
            Some(Risk::Dangerous)
        );
        let c = el(ControlKind::ComboBox, "Choose your mode");
        assert_eq!(
            classify(&ActionKind::Select { option: "Dark" }, Some(&c), None, &w).risk(),
            Some(Risk::Normal)
        );
        assert_eq!(
            classify(
                &ActionKind::Select {
                    option: "Delete all"
                },
                Some(&c),
                None,
                &w
            )
            .risk(),
            Some(Risk::Dangerous)
        );
        assert_eq!(
            classify(&ActionKind::Expand, Some(&c), None, &w).risk(),
            Some(Risk::Safe)
        );
        assert_eq!(
            classify(&ActionKind::Click, None, None, &w).risk(),
            Some(Risk::Dangerous)
        );
    }

    #[test]
    fn text_entry() {
        let w = win("chrome.exe");
        let st = |name: &str| {
            classify(
                &ActionKind::SetText { text: "x" },
                Some(&el(ControlKind::Edit, name)),
                None,
                &w,
            )
        };
        assert_eq!(st("Search").risk(), Some(Risk::Normal));
        assert_eq!(st("Subject").risk(), Some(Risk::Normal));
        for f in [
            "Card number",
            "CVV",
            "IBAN",
            "Account number",
            "SSN",
            "Aadhaar number",
            "PAN",
            "Enter OTP",
        ] {
            assert_eq!(st(f).risk(), Some(Risk::Dangerous), "{f}");
        }
        assert_eq!(st("Company name").risk(), Some(Risk::Normal));
        assert_eq!(st("Pinned notes").risk(), Some(Risk::Normal));
        let mut p = el(ControlKind::Edit, "Password");
        p.is_password = true;
        assert!(matches!(
            classify(&ActionKind::SetText { text: "x" }, Some(&p), None, &w),
            Verdict::Refuse(_)
        ));
        let long = "a".repeat(3000);
        assert_eq!(
            classify(
                &ActionKind::SetText { text: &long },
                Some(&el(ControlKind::Edit, "Body")),
                None,
                &w
            )
            .risk(),
            Some(Risk::Dangerous)
        );
    }

    #[test]
    fn keys_in_composers() {
        let body = el(ControlKind::Edit, "Message body");
        let k = |combo: &str, w: &TargetWindow| {
            classify(&ActionKind::Keys { combo }, None, Some(&body), w).risk()
        };
        assert_eq!(k("Enter", &win("Slack.exe")), Some(Risk::Dangerous));
        assert_eq!(k("Ctrl+Enter", &win("OUTLOOK.EXE")), Some(Risk::Dangerous));
        assert_eq!(k("Enter", &win("Discord.exe")), Some(Risk::Dangerous));
        assert_eq!(
            k(
                "Enter",
                &browser("Inbox - Gmail", "https://mail.google.com/mail/u/0")
            ),
            Some(Risk::Dangerous)
        );
        assert_eq!(
            k(
                "Enter",
                &browser("(3) WhatsApp", "https://web.whatsapp.com/")
            ),
            Some(Risk::Dangerous)
        );
        assert_eq!(
            k("Enter", &browser("Rust docs", "https://doc.rust-lang.org")),
            Some(Risk::Normal)
        );
        assert_eq!(k("Enter", &win("notepad.exe")), Some(Risk::Normal));
        assert_eq!(k("Shift+Enter", &win("Slack.exe")), Some(Risk::Normal));
        assert_eq!(k("Ctrl+B", &win("Slack.exe")), Some(Risk::Normal));
        assert_eq!(k("Alt+F4", &win("notepad.exe")), Some(Risk::Dangerous));
        assert!(matches!(
            classify(
                &ActionKind::Keys { combo: "Win+L" },
                None,
                None,
                &win("a.exe")
            ),
            Verdict::Refuse(_)
        ));
        assert!(matches!(
            classify(
                &ActionKind::Keys { combo: "Ctrl+Nope" },
                None,
                None,
                &win("a.exe")
            ),
            Verdict::Refuse(_)
        ));
        // Enter on a button in a chat app is not a composer submit.
        let btn = el(ControlKind::Button, "Emoji");
        assert_eq!(
            classify(
                &ActionKind::Keys { combo: "Enter" },
                None,
                Some(&btn),
                &win("Slack.exe")
            )
            .risk(),
            Some(Risk::Normal)
        );
    }

    #[test]
    fn safe_and_pixel() {
        let w = win("a.exe");
        assert_eq!(
            classify(&ActionKind::Scroll, None, None, &w).risk(),
            Some(Risk::Safe)
        );
        assert_eq!(
            classify(&ActionKind::Focus, None, None, &w).risk(),
            Some(Risk::Safe)
        );
        assert_eq!(
            classify(&ActionKind::Pixel, None, None, &w).risk(),
            Some(Risk::Dangerous)
        );
    }

    #[test]
    fn word_helpers() {
        assert_eq!(words_of("sendButton_Main-x"), "send button main x");
        assert!(has_word("reply all now", "reply all"));
        assert!(!has_word("resend", "send"));
        assert!(has_word("कृपया भेजें", "भेजें"));
    }
}
