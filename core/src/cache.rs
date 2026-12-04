//! Object cache (constitution 21): get / set / delete with tags and a
//! lifetime, kept in process memory. Tags are flushed from hooks: when a post
//! changes, every key tagged "post:<id>", "type:<type>" or "content" goes.
//! The store is replaceable by a plugin with the role `cache_backend`.

use serde_json::Value as Json;
use std::collections::{HashMap, HashSet};
use std::sync::RwLock;
use std::time::{Duration, Instant};

struct Entry {
    value: Json,
    expires: Instant,
    tags: Vec<String>,
}

#[derive(Default)]
pub struct MemoryCache {
    entries: RwLock<HashMap<String, Entry>>,
    by_tag: RwLock<HashMap<String, HashSet<String>>>,
}

/// Upper bound on the number of keys; the oldest expiring ones go first.
const MAX_KEYS: usize = 50_000;

impl MemoryCache {
    pub fn get(&self, key: &str) -> Option<Json> {
        let g = self.entries.read().ok()?;
        let e = g.get(key)?;
        if e.expires <= Instant::now() {
            return None;
        }
        Some(e.value.clone())
    }

    pub fn set(&self, key: &str, value: Json, ttl: Duration, tags: &[String]) {
        let Ok(mut g) = self.entries.write() else { return };
        if g.len() >= MAX_KEYS {
            let now = Instant::now();
            g.retain(|_, e| e.expires > now);
            if g.len() >= MAX_KEYS {
                if let Some(k) = g.iter().min_by_key(|(_, e)| e.expires).map(|(k, _)| k.clone()) {
                    g.remove(&k);
                }
            }
        }
        g.insert(key.to_string(), Entry { value, expires: Instant::now() + ttl, tags: tags.to_vec() });
        drop(g);
        if let Ok(mut t) = self.by_tag.write() {
            for tag in tags {
                t.entry(tag.clone()).or_default().insert(key.to_string());
            }
        }
    }

    pub fn delete(&self, key: &str) {
        if let Ok(mut g) = self.entries.write() {
            g.remove(key);
        }
    }

    /// Removes every key carrying one of the tags; returns how many went.
    pub fn flush_tags(&self, tags: &[String]) -> usize {
        let mut keys = HashSet::new();
        if let Ok(mut t) = self.by_tag.write() {
            for tag in tags {
                if let Some(ks) = t.remove(tag) {
                    keys.extend(ks);
                }
            }
        }
        let mut n = 0;
        if let Ok(mut g) = self.entries.write() {
            for k in keys {
                if g.remove(&k).is_some() {
                    n += 1;
                }
            }
        }
        n
    }

    pub fn flush_all(&self) {
        if let Ok(mut g) = self.entries.write() {
            g.clear();
        }
        if let Ok(mut t) = self.by_tag.write() {
            t.clear();
        }
    }

    pub fn len(&self) -> usize {
        self.entries.read().map(|g| g.len()).unwrap_or(0)
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    pub fn tags_of(&self, key: &str) -> Vec<String> {
        self.entries.read().ok().and_then(|g| g.get(key).map(|e| e.tags.clone())).unwrap_or_default()
    }
}

pub fn global() -> &'static MemoryCache {
    static C: std::sync::OnceLock<MemoryCache> = std::sync::OnceLock::new();
    C.get_or_init(MemoryCache::default)
}

/// Tags flushed when a post changes.
pub fn post_tags(id: i64, ptype: &str) -> Vec<String> {
    vec![format!("post:{id}"), format!("type:{ptype}"), "content".into()]
}

/// Called by the core after content, terms, settings or menus change.
/// Keys tagged "content" (pages of the page cache, fragments) go on every change.
pub fn invalidate(app: &crate::app::App, mut tags: Vec<String>) {
    if !tags.iter().any(|t| t == "content") {
        tags.push("content".into());
    }
    global().flush_tags(&tags);
    let _ = crate::hooks::do_action_sync(app, "cache_invalidated", &serde_json::json!({"tags": tags}));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tags_and_ttl() {
        let c = MemoryCache::default();
        c.set("a", Json::from(1), Duration::from_secs(60), &["post:1".into(), "content".into()]);
        c.set("b", Json::from(2), Duration::from_secs(60), &["post:2".into()]);
        c.set("c", Json::from(3), Duration::from_millis(1), &[]);
        std::thread::sleep(Duration::from_millis(5));
        assert_eq!(c.get("a"), Some(Json::from(1)));
        assert_eq!(c.get("c"), None);
        assert_eq!(c.flush_tags(&["content".into()]), 1);
        assert_eq!(c.get("a"), None);
        assert_eq!(c.get("b"), Some(Json::from(2)));
    }
}
