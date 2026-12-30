//! Addresses under which a browser can open an artifact for a short time.

use std::{
    collections::HashMap,
    sync::{Arc, Mutex, PoisonError},
};

use huxflux_kernel::{ArtifactId, Error, Result, Token, hash_secret};

pub(crate) const LASTS_MS: i64 = 60 * 60 * 1000;
const MOST: usize = 200;

/// The open ones. They end with the hub, and the app then asks for a new one. Copies are the same list.
#[derive(Clone, Debug, Default)]
pub struct Views(Arc<Mutex<HashMap<String, View>>>);

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct View {
    pub(crate) artifact: ArtifactId,
    pub(crate) version: u32,
    /// Who asked for it. It ends when they are signed out.
    pub(crate) client: String,
    pub(crate) until_ms: i64,
}

impl Views {
    /// The secret part of the address. Whoever has it can see this version, and nothing else.
    pub(crate) fn open(&self, view: View, now_ms: i64) -> Result<Token> {
        let secret = Token::generate("view")?;
        let mut views = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        views.retain(|_, view| view.until_ms > now_ms);
        if views.len() >= MOST
            && let Some(oldest) =
                views.iter().min_by_key(|(_, view)| view.until_ms).map(|(key, _)| key.clone())
        {
            views.remove(&oldest);
        }
        views.insert(secret.hash(), view);
        Ok(secret)
    }

    pub(crate) fn get(&self, secret: &str, now_ms: i64) -> Result<View> {
        let views = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        let found = views.get(&hash_secret(secret)).filter(|view| view.until_ms > now_ms);
        found.cloned().ok_or_else(ended)
    }
}

pub(crate) fn ended() -> Error {
    Error::not_found("view_ended", "This address doesn't work anymore. Open the artifact again.")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn view(until_ms: i64) -> View {
        View { artifact: ArtifactId::generate(), version: 1, client: "a".into(), until_ms }
    }

    #[test]
    fn an_address_works_only_for_its_time() {
        let (views, one) = (Views::default(), view(100));
        let secret = views.open(one.clone(), 0).unwrap();
        assert_eq!(views.get(secret.reveal(), 99).unwrap(), one);
        assert_eq!(views.get(secret.reveal(), 100).unwrap_err().code(), "view_ended");
        assert_eq!(views.get("", 0).unwrap_err().code(), "view_ended");
        assert_eq!(views.get(&secret.hash(), 0).unwrap_err().code(), "view_ended");
    }

    #[test]
    fn there_are_never_too_many() {
        let views = Views::default();
        let first = views.open(view(1), 0).unwrap();
        let second = views.open(view(2), 0).unwrap();
        for _ in 1..MOST {
            views.open(view(9), 0).unwrap();
        }
        assert!(views.get(first.reveal(), 0).is_err());
        assert!(views.get(second.reveal(), 0).is_ok());
        assert_eq!(views.0.lock().unwrap().len(), MOST);
        views.open(view(20), 10).unwrap();
        assert_eq!(views.0.lock().unwrap().len(), 1, "what has ended is forgotten");
    }
}
