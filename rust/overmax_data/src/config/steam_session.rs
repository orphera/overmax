//! Read most-recent Steam login id from `loginusers.vdf` (same logic as Python `steam_session.py`).

#[cfg(target_os = "linux")]
mod linux;
#[cfg(target_os = "windows")]
mod windows;

use std::collections::HashMap;
use std::fs;
use std::path::Path;

#[cfg(target_os = "linux")]
use linux::find_steam_path;
#[cfg(target_os = "windows")]
use windows::find_steam_path;

#[derive(Clone, Debug, PartialEq)]
pub struct SteamUser {
    pub steam_id: String,
    pub persona_name: String,
    pub account_name: String,
    /// 최근에 쓴 계정일수록 크다: MostRecent, AutoLogin, Timestamp 순으로 본다.
    recency: (bool, bool, u64),
}

pub fn all_login_users() -> Vec<SteamUser> {
    read_loginusers_vdf()
        .map(|vdf| login_users(&vdf))
        .unwrap_or_default()
}

pub fn most_recent_steam_id() -> Option<String> {
    most_recent(all_login_users())
}

fn most_recent(users: Vec<SteamUser>) -> Option<String> {
    users
        .into_iter()
        .max_by(|a, b| (a.recency, &a.steam_id).cmp(&(b.recency, &b.steam_id)))
        .map(|user| user.steam_id)
}

fn login_users(vdf: &str) -> Vec<SteamUser> {
    let Some(VdfVal::Obj(users)) = parse_vdf(vdf).remove("users") else {
        return Vec::new();
    };
    users
        .into_iter()
        .filter_map(|(steam_id, attrs)| {
            let VdfVal::Obj(attrs) = attrs else {
                return None;
            };
            let text = |key: &str| match attrs.get(key) {
                Some(VdfVal::Str(s)) => s.as_str(),
                _ => "",
            };
            Some(SteamUser {
                steam_id,
                persona_name: text("personaname").to_string(),
                account_name: text("accountname").to_string(),
                recency: (
                    text("mostrecent") == "1",
                    text("autologin") == "1",
                    text("timestamp").parse().unwrap_or(0),
                ),
            })
        })
        .collect()
}

fn read_loginusers_vdf() -> Option<String> {
    let steam = find_steam_path()?;
    let path = Path::new(&steam).join("config").join("loginusers.vdf");
    fs::read_to_string(path).ok()
}

#[derive(Debug, Clone)]
enum VdfVal {
    Str(String),
    Obj(HashMap<String, VdfVal>),
}

/// Minimal VDF parser (mirrors Python `parse_vdf` in `steam_session.py`).
fn parse_vdf(content: &str) -> HashMap<String, VdfVal> {
    let mut map_stack: Vec<HashMap<String, VdfVal>> = vec![HashMap::new()];
    let mut key_stack: Vec<String> = Vec::new();
    let mut pending_key: Option<String> = None;

    for raw in content.lines() {
        let line = raw.trim();
        if line.is_empty() || line.starts_with("//") || line.starts_with('#') {
            continue;
        }
        if line == "{" {
            if let Some(k) = pending_key.take() {
                key_stack.push(k.to_lowercase());
                map_stack.push(HashMap::new());
            }
            continue;
        }
        if line == "}" {
            if map_stack.len() > 1 {
                if let (Some(done), Some(key)) = (map_stack.pop(), key_stack.pop()) {
                    if let Some(parent) = map_stack.last_mut() {
                        parent.insert(key, VdfVal::Obj(done));
                    }
                }
            }
            continue;
        }
        if let Some((k, v)) = parse_quoted_key_value_line(line) {
            if let Some(parent) = map_stack.last_mut() {
                parent.insert(k.to_lowercase(), VdfVal::Str(v));
            }
            pending_key = None;
        } else if let Some(k) = parse_quoted_key_open_brace(line) {
            key_stack.push(k.to_lowercase());
            map_stack.push(HashMap::new());
            pending_key = None;
        } else if let Some(k) = parse_quoted_key_only_line(line) {
            pending_key = Some(k.to_lowercase());
        }
    }
    map_stack.into_iter().next().unwrap_or_default()
}

fn parse_quoted_key_value_line(line: &str) -> Option<(String, String)> {
    let s = line.trim();
    let rest = s.strip_prefix('"')?;
    let (key, rest) = take_until_quote(rest)?;
    let rest = rest.trim();
    let rest = rest.strip_prefix('"')?;
    let (value, tail) = take_until_quote(rest)?;
    if !tail.trim().is_empty() {
        return None;
    }
    Some((key, value))
}

fn parse_quoted_key_only_line(line: &str) -> Option<String> {
    let s = line.trim();
    if s.contains('{') {
        return None;
    }
    let rest = s.strip_prefix('"')?;
    let (key, tail) = take_until_quote(rest)?;
    if !tail.trim().is_empty() {
        return None;
    }
    Some(key)
}

fn parse_quoted_key_open_brace(line: &str) -> Option<String> {
    let s = line.trim();
    if !s.contains('{') {
        return None;
    }
    let before = s.split('{').next()?.trim();
    let rest = before.strip_prefix('"')?;
    let (key, tail) = take_until_quote(rest)?;
    if !tail.trim().is_empty() {
        return None;
    }
    Some(key)
}

fn take_until_quote(s: &str) -> Option<(String, &str)> {
    let mut i = 0;
    let bytes = s.as_bytes();
    while i < bytes.len() {
        if bytes[i] == b'"' {
            return Some((s[..i].to_string(), &s[i + 1..]));
        }
        i += 1;
    }
    None
}

#[cfg(test)]
mod tests {
    use super::{login_users, most_recent};

    fn vdf(users: &[(&str, &str)]) -> String {
        let users: String = users
            .iter()
            .map(|(id, attrs)| format!("\t\"{id}\"\n\t{{\n{attrs}\n\t}}\n"))
            .collect();
        format!("\"users\"\n{{\n{users}}}\n")
    }

    #[test]
    fn login_users_are_read() {
        let text = vdf(&[("1", "\"AccountName\" \"test\"\n\"PersonaName\" \"Tester\"")]);
        let users = login_users(&text);
        assert_eq!(users.len(), 1);
        assert_eq!(users[0].steam_id, "1");
        assert_eq!(users[0].account_name, "test");
        assert_eq!(users[0].persona_name, "Tester");
        assert!(login_users("").is_empty());
    }

    #[test]
    fn the_most_recent_account_is_always_the_same_one() {
        let old = "\"Timestamp\" \"10\"";
        let new = "\"Timestamp\" \"20\"";
        let auto = "\"AutoLogin\" \"1\"";
        let recent = "\"MostRecent\" \"1\"";
        for (users, expected) in [
            (vec![("1", recent), ("2", auto), ("3", new)], Some("1")),
            (vec![("1", old), ("2", auto), ("3", new)], Some("2")),
            (vec![("1", old), ("2", new)], Some("2")),
            (vec![("1", ""), ("2", "")], Some("2")),
            (vec![], None),
        ] {
            // 표의 순서는 읽을 때마다 다르므로 여러 번 확인한다.
            for _ in 0..20 {
                assert_eq!(most_recent(login_users(&vdf(&users))).as_deref(), expected);
            }
        }
    }
}
