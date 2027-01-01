//! Command IDs and canonical shortcuts only. Building an assignment or an
//! import preview never mutates the live map; the caller commits it on approval.
use anyhow::{Result, anyhow, ensure};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};

pub fn valid(key: &str) -> bool {
    let (ctrl, s) = key
        .strip_prefix("Ctrl+")
        .map_or((false, key), |s| (true, s));
    let (alt, s) = s.strip_prefix("Alt+").map_or((false, s), |s| (true, s));
    let s = s.strip_prefix("Shift+").unwrap_or(s);
    if let Some(n) = s.strip_prefix('F')
        && matches!(
            n,
            "1" | "2" | "3" | "4" | "5" | "6" | "7" | "8" | "9" | "10" | "11" | "12"
        )
    {
        return !(alt && n == "4" || cfg!(target_os = "windows") && n == "12");
    }
    if !ctrl || (cfg!(target_os = "macos") && matches!(key, "Ctrl+Q" | "Ctrl+H" | "Ctrl+M")) {
        return false;
    }
    if alt
        && !cfg!(target_os = "macos")
        && !matches!(s, "Up" | "Down" | "Left" | "Right" | "Home" | "End")
    {
        return false; // Preserve AltGr text.
    }
    if cfg!(target_os = "macos") && matches!(s, "[" | "]") {
        return true;
    }
    matches!(
        s,
        "," | "Tab" | "Up" | "Down" | "Left" | "Right" | "Home" | "End"
    ) || (s.len() == 1
        && (s.as_bytes()[0].is_ascii_uppercase() || s.as_bytes()[0].is_ascii_digit()))
}

pub type Map = BTreeMap<String, Vec<String>>;

const VERSION: u8 = 1;
fn invalid() -> &'static str {
    tr!(
        "キー割当のファイル形式が不正です",
        "Invalid shortcut file format",
        "快捷键文件格式无效",
        "단축키 파일 형식이 잘못되었습니다"
    )
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct File {
    version: u8,
    // A list lets us detect duplicate IDs instead of accepting the last value.
    bindings: Vec<Binding>,
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Binding {
    id: String,
    keys: Vec<String>,
}

pub fn encode(map: &Map) -> Result<Vec<u8>> {
    let bindings = map
        .iter()
        .map(|(id, keys)| Binding {
            id: id.clone(),
            keys: keys.clone(),
        })
        .collect();
    serde_json::to_vec_pretty(&File {
        version: VERSION,
        bindings,
    })
    .map_err(|_| anyhow!(invalid()))
}

fn decode(bytes: &[u8]) -> Result<Map> {
    // Serde diagnostics can include fragments of an imported file.
    let file: File = serde_json::from_slice(bytes).map_err(|_| anyhow!(invalid()))?;
    ensure!(
        file.version == VERSION,
        tr!(
            "キー割当の形式版が未対応です",
            "Unsupported shortcut format version",
            "不支持此快捷键格式版本",
            "지원하지 않는 단축키 형식 버전입니다"
        )
    );
    let mut map = Map::new();
    for Binding { id, keys } in file.bindings {
        ensure!(
            !id.is_empty() && !id.chars().any(char::is_control),
            invalid()
        );
        ensure!(
            map.insert(id, keys).is_none(),
            tr!(
                "キー割当の項目が重複しています",
                "Duplicate shortcut entry",
                "快捷键条目重复",
                "단축키 항목이 중복되었습니다"
            )
        );
    }
    Ok(map)
}

pub fn without(bytes: &[u8], id: &str) -> Result<Option<Vec<u8>>> {
    let mut entries = decode(bytes)?;
    entries.remove(id).map(|_| encode(&entries)).transpose()
}

fn check(map: &Map) -> Result<()> {
    let mut used = BTreeSet::new();
    for key in map.values().flatten() {
        ensure!(
            !key.is_empty() && used.insert(key),
            tr!(
                "キー割当が重複しています",
                "Duplicate shortcut",
                "快捷键重复",
                "단축키가 중복되었습니다"
            )
        );
    }
    Ok(())
}

/// Internal files store overrides. An absent ID inherits its default; an
/// explicit empty list disables every default shortcut for that command.
pub fn load(bytes: &[u8], defaults: &Map, valid: fn(&str) -> bool) -> Result<Map> {
    let mut next = defaults.clone();
    let saved = decode(bytes)?;
    // A user's existing shortcut takes precedence over a newly introduced
    // view shortcut. Two explicit assignments still constitute an error.
    for (id, keys) in &mut next {
        if id.starts_with("view.") && !saved.contains_key(id) {
            keys.retain(|key| {
                !saved
                    .iter()
                    .any(|(other, assigned)| defaults.contains_key(other) && assigned.contains(key))
            });
        }
    }
    for (id, keys) in saved {
        ensure!(
            keys.iter().all(|k| valid(k)),
            tr!(
                "利用できないキーが保存されています",
                "Saved key is unavailable",
                "保存的按键不可用",
                "저장된 키를 사용할 수 없습니다"
            )
        );
        if let Some(entry) = next.get_mut(&id) {
            *entry = keys;
        }
    }
    check(&next)?;
    Ok(next)
}

pub fn owner<'a>(map: &'a Map, key: &str) -> Option<&'a str> {
    map.iter()
        .find(|(_, keys)| keys.iter().any(|k| k == key))
        .map(|(id, _)| id.as_str())
}

pub fn assign(map: &Map, id: &str, keys: Vec<String>, reassign: bool) -> Result<Map> {
    ensure!(
        map.contains_key(id),
        tr!(
            "割当先の機能がありません",
            "Command not found",
            "找不到要分配的命令",
            "지정할 명령이 없습니다"
        )
    );
    let mut next = map.clone();
    if reassign {
        for list in next.values_mut() {
            list.retain(|key| !keys.contains(key));
        }
    }
    next.insert(id.to_owned(), keys);
    check(&next)?;
    Ok(next)
}

#[derive(Debug)]
pub struct Preview {
    pub map: Map,
    pub unknown: usize,
    pub missing_macros: usize,
    pub unsupported: usize,
    pub conflicts: usize,
}

/// Import is a batch, not a sequence of assignments. Count exclusions per
/// command and keep all previous shortcuts for each excluded command.
pub fn preview(bytes: &[u8], current: &Map, valid: fn(&str) -> bool) -> Result<Preview> {
    check(current)?;
    let mut result = Preview {
        map: current.clone(),
        unknown: 0,
        missing_macros: 0,
        unsupported: 0,
        conflicts: 0,
    };
    let mut changes = Map::new();
    for (id, keys) in decode(bytes)? {
        let Some(old) = current.get(&id) else {
            if id.starts_with("macro.user.") {
                result.missing_macros += 1;
            } else {
                result.unknown += 1;
            }
            continue;
        };
        if keys.iter().any(|k| !valid(k)) {
            result.unsupported += 1;
        } else if old != &keys {
            changes.insert(id, keys);
        }
    }

    // Compare the proposed final owners, so swaps and cycles need no special
    // case. If two commands request a key, neither request takes precedence.
    let mut claims = BTreeMap::new();
    let mut rejected = Vec::new();
    for (id, original) in current {
        for key in changes.get(id).unwrap_or(original) {
            if let Some(other) = claims.insert(key.clone(), id) {
                rejected.push(other);
                rejected.push(id);
            }
        }
    }
    // Restoring a command's previous keys can block other changes. Each
    // pending ID is removed at most once, including in cyclic assignments.
    while let Some(id) = rejected.pop() {
        if changes.remove(id).is_none() {
            continue;
        }
        result.conflicts += 1;
        for previous in &current[id] {
            if let Some(&claimant) = claims.get(previous) {
                rejected.push(claimant);
            }
        }
    }
    result.map.extend(changes);
    check(&result.map)?;
    Ok(result)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn valid(key: &str) -> bool {
        matches!(
            key,
            "ctrl+n"
                | "ctrl+o"
                | "ctrl+s"
                | "ctrl+shift+s"
                | "ctrl+y"
                | "ctrl+shift+z"
                | "f6"
                | "f7"
        )
    }

    fn defaults() -> Map {
        Map::from([
            ("new".into(), vec!["ctrl+n".into()]),
            ("open".into(), vec!["ctrl+o".into()]),
            ("save".into(), vec!["ctrl+s".into()]),
            ("redo".into(), vec!["ctrl+shift+z".into(), "ctrl+y".into()]),
            ("macro.user.麦".into(), vec![]),
        ])
    }

    #[test]
    fn reassign_only_after_confirmation_and_preserve_unrelated_aliases() -> Result<()> {
        let current = defaults();
        assert_eq!(owner(&current, "ctrl+y"), Some("redo"));
        assert!(assign(&current, "open", vec!["ctrl+y".into()], false).is_err());
        let candidate = assign(&current, "open", vec!["ctrl+y".into()], true)?;
        assert_eq!(owner(&candidate, "ctrl+y"), Some("open"));
        assert_eq!(candidate["redo"], ["ctrl+shift+z"]);
        assert_eq!(owner(&candidate, "ctrl+o"), None);
        assert_eq!(current, defaults()); // cancelling the candidate
        let unbound = assign(&candidate, "open", vec![], false)?;
        let reset = assign(&unbound, "redo", current["redo"].clone(), false)?;
        assert_eq!(reset["redo"], current["redo"]);
        assert!(assign(&current, "unknown", vec![], true).is_err());
        assert!(assign(&current, "save", vec!["f7".into(), "f7".into()], true).is_err());
        Ok(())
    }

    #[test]
    fn existing_keys_take_precedence_over_new_view_shortcuts() -> Result<()> {
        let mut defaults = defaults();
        defaults.insert("view.focusOther".into(), vec!["f6".into()]);
        let mut saved = Map::from([("open".into(), vec!["f6".into()])]);
        let loaded = load(&encode(&saved)?, &defaults, valid)?;
        assert!(loaded["view.focusOther"].is_empty());
        assert_eq!(owner(&loaded, "f6"), Some("open"));
        saved.insert("view.focusOther".into(), vec!["f6".into()]);
        assert!(load(&encode(&saved)?, &defaults, valid).is_err());
        Ok(())
    }

    #[test]
    fn local_overrides_inherit_new_defaults_and_ignore_removed_macros() -> Result<()> {
        let defaults = defaults();
        let diff = Map::from([
            ("save".into(), vec![]),
            ("new".into(), vec!["ctrl+s".into()]),
            ("macro.user.removed".into(), vec!["f6".into()]),
        ]);
        let loaded = load(&encode(&diff)?, &defaults, valid)?;
        assert_eq!(loaded["redo"], defaults["redo"]);
        assert!(loaded["save"].is_empty());
        assert_eq!(owner(&loaded, "ctrl+s"), Some("new"));
        assert_eq!(owner(&loaded, "f6"), None);
        assert_eq!(loaded.len(), defaults.len());
        for key in ["ctrl+y", "unavailable"] {
            let diff = Map::from([("open".into(), vec![key.into()])]);
            assert!(load(&encode(&diff)?, &defaults, valid).is_err());
        }
        Ok(())
    }

    #[test]
    fn import_allows_cycles_clear_and_new_owners_in_one_batch() -> Result<()> {
        let current = defaults();
        let imports = Map::from([
            ("new".into(), current["open"].clone()),
            ("open".into(), current["save"].clone()),
            ("save".into(), current["new"].clone()),
            ("redo".into(), vec![]),
            ("macro.user.麦".into(), vec!["ctrl+y".into()]),
        ]);
        let bytes = encode(&imports)?;
        let p = preview(&bytes, &current, valid)?;
        assert_eq!(p.conflicts, 0);
        assert_eq!(p.map, imports);
        assert_eq!(load(&bytes, &current, valid)?, p.map);
        assert_eq!(encode(&p.map)?, bytes);
        assert_eq!(current, defaults());
        Ok(())
    }

    #[test]
    fn import_exclusions_cascade_without_losing_any_previous_keys() -> Result<()> {
        let current = defaults();
        let incoming = Map::from([
            ("future".into(), vec!["f6".into()]),
            ("macro.user.not_installed".into(), vec!["f6".into()]),
            (
                "redo".into(),
                vec!["ctrl+shift+s".into(), "platform-only".into()],
            ),
            ("save".into(), vec!["ctrl+y".into()]),
            ("open".into(), vec!["ctrl+s".into()]),
            ("new".into(), vec!["ctrl+o".into()]),
            ("macro.user.麦".into(), vec!["f6".into()]),
        ]);
        let p = preview(&encode(&incoming)?, &current, valid)?;
        assert_eq!(
            (p.unknown, p.missing_macros, p.unsupported, p.conflicts),
            (1, 1, 1, 3)
        );
        let mut expected = current.clone();
        expected.insert("macro.user.麦".into(), vec!["f6".into()]);
        assert_eq!(p.map, expected);
        Ok(())
    }

    #[test]
    fn duplicate_claims_do_not_depend_on_command_order() -> Result<()> {
        let current = defaults();
        let incoming = Map::from([
            ("open".into(), vec!["f7".into()]),
            ("new".into(), vec!["f7".into()]),
            ("save".into(), vec!["f6".into(), "f6".into()]),
            ("redo".into(), current["redo"].clone()),
        ]);
        let p = preview(&encode(&incoming)?, &current, valid)?;
        assert_eq!(p.conflicts, 3);
        assert_eq!(p.map, current);
        Ok(())
    }

    #[test]
    fn invalid_files_never_leak_imported_content_or_change_the_current_map() {
        let current = defaults();
        for raw in [
            r#"{"version":1,"bindings":[{"id":"secret","keys":[]},{"id":"secret","keys":[]}]}"#,
            r#"{"version":1,"bindings":[],"secret":"private"}"#,
            r#"{"version":2,"bindings":[]}"#,
            r#"{"version":1,"bindings":[{"id":"x","keys":["f6"],"secret":1}]}"#,
            r#"{"version":1,"bindings":[{"id":"secret","keys":"f6"}]}"#,
            "secret",
        ] {
            let bytes = raw.as_bytes();
            assert!(
                !preview(bytes, &current, valid)
                    .unwrap_err()
                    .to_string()
                    .contains("secret")
            );
            assert!(
                !load(bytes, &current, valid)
                    .unwrap_err()
                    .to_string()
                    .contains("secret")
            );
        }
        assert_eq!(current, defaults());
    }
}
