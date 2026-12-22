//! API key storage (BYOK).
//!
//! On Windows keys live in **Credential Manager** (generic credentials named
//! `WinAssist/<provider>`), protected by the user's Windows login. They are
//! never written to config.json or logs. An environment variable
//! `WINASSIST_<PROVIDER>_API_KEY` overrides the stored key (handy for dev).

use assistant_core::llm::ProviderKind;
use assistant_core::speech::SpeechService;

fn env_name(kind: ProviderKind) -> String {
    format!("WINASSIST_{}_API_KEY", kind.id().to_uppercase())
}

fn target(kind: ProviderKind) -> String {
    format!("WinAssist/{}", kind.id())
}

pub fn get(kind: ProviderKind) -> Option<String> {
    if let Ok(v) = std::env::var(env_name(kind))
        && !v.trim().is_empty()
    {
        return Some(v);
    }
    imp::read(&target(kind))
}

pub fn set(kind: ProviderKind, key: &str) -> anyhow::Result<()> {
    imp::write(&target(kind), key.trim())
}

pub fn delete(kind: ProviderKind) -> anyhow::Result<()> {
    imp::delete(&target(kind))
}

/// The key for a speech service. DeepSeek and OpenAI share the chat key.
pub fn get_speech(s: SpeechService) -> Option<String> {
    if let Some(kind) = s.chat_provider() {
        return get(kind);
    }
    if let Ok(v) = std::env::var(format!(
        "WINASSIST_SPEECH_{}_API_KEY",
        s.id().to_uppercase()
    )) && !v.trim().is_empty()
    {
        return Some(v);
    }
    imp::read(&speech_target(s))
}

pub fn set_speech(s: SpeechService, key: &str) -> anyhow::Result<()> {
    match s.chat_provider() {
        Some(kind) => set(kind, key),
        None => imp::write(&speech_target(s), key.trim()),
    }
}

fn speech_target(s: SpeechService) -> String {
    format!("WinAssist/speech-{}", s.id())
}

/// Other secrets (e.g. the phone pairing key) under an explicit target name.
#[allow(dead_code)]
pub fn read_named(target: &str) -> Option<String> {
    imp::read(target)
}
#[allow(dead_code)]
pub fn write_named(target: &str, secret: &str) -> anyhow::Result<()> {
    imp::write(target, secret)
}

/// Show only the last 4 characters.
pub fn mask(key: &str) -> String {
    let tail: String = key
        .chars()
        .rev()
        .take(4)
        .collect::<Vec<_>>()
        .into_iter()
        .rev()
        .collect();
    format!("••••••••{tail}")
}

#[cfg(windows)]
mod imp {
    use windows::Win32::Foundation::ERROR_NOT_FOUND;
    use windows::Win32::Security::Credentials::{
        CRED_FLAGS, CRED_PERSIST_LOCAL_MACHINE, CRED_TYPE_GENERIC, CREDENTIALW, CredDeleteW,
        CredFree, CredReadW, CredWriteW,
    };
    use windows::core::{HSTRING, PWSTR};

    pub fn read(target: &str) -> Option<String> {
        let name = HSTRING::from(target);
        let mut out: *mut CREDENTIALW = std::ptr::null_mut();
        unsafe {
            CredReadW(&name, CRED_TYPE_GENERIC, None, &mut out).ok()?;
            let c = &*out;
            let blob = std::slice::from_raw_parts(c.CredentialBlob, c.CredentialBlobSize as usize);
            let s = String::from_utf8(blob.to_vec()).ok();
            CredFree(out as *const _);
            s
        }
    }

    pub fn write(target: &str, secret: &str) -> anyhow::Result<()> {
        let mut name: Vec<u16> = target.encode_utf16().chain(Some(0)).collect();
        let mut user: Vec<u16> = "WinAssist".encode_utf16().chain(Some(0)).collect();
        let mut blob = secret.as_bytes().to_vec();
        let cred = CREDENTIALW {
            Flags: CRED_FLAGS(0),
            Type: CRED_TYPE_GENERIC,
            TargetName: PWSTR(name.as_mut_ptr()),
            CredentialBlobSize: blob.len() as u32,
            CredentialBlob: blob.as_mut_ptr(),
            Persist: CRED_PERSIST_LOCAL_MACHINE,
            UserName: PWSTR(user.as_mut_ptr()),
            ..Default::default()
        };
        unsafe { CredWriteW(&cred, 0) }
            .map_err(|e| anyhow::anyhow!("Credential Manager: {}", e.message()))?;
        blob.fill(0);
        Ok(())
    }

    pub fn delete(target: &str) -> anyhow::Result<()> {
        match unsafe { CredDeleteW(&HSTRING::from(target), CRED_TYPE_GENERIC, None) } {
            Ok(()) => Ok(()),
            Err(e) if e.code() == ERROR_NOT_FOUND.to_hresult() => Ok(()),
            Err(e) => Err(anyhow::anyhow!("Credential Manager: {}", e.message())),
        }
    }
}

#[cfg(not(windows))]
mod imp {
    //! Development fallback: keys are kept in memory for the session only.
    use std::collections::HashMap;
    use std::sync::Mutex;
    static STORE: Mutex<Option<HashMap<String, String>>> = Mutex::new(None);

    pub fn read(target: &str) -> Option<String> {
        STORE.lock().unwrap().as_ref()?.get(target).cloned()
    }
    pub fn write(target: &str, secret: &str) -> anyhow::Result<()> {
        STORE
            .lock()
            .unwrap()
            .get_or_insert_with(HashMap::new)
            .insert(target.into(), secret.into());
        Ok(())
    }
    pub fn delete(target: &str) -> anyhow::Result<()> {
        if let Some(m) = STORE.lock().unwrap().as_mut() {
            m.remove(target);
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn masks() {
        assert_eq!(mask("sk-abcdef1234"), "••••••••1234");
    }
}
