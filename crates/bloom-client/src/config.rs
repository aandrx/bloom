use serde::{Deserialize, Serialize};
use std::{
    collections::HashMap,
    fs::{self, File, OpenOptions},
    io::{self, Write},
    path::{Path, PathBuf},
    sync::atomic::{AtomicU64, Ordering},
};

static TEMP_FILE_SEQUENCE: AtomicU64 = AtomicU64::new(0);

fn default_true() -> bool {
    true
}

/// The newest message the user has seen in one conversation. This is local
/// navigation state only: it is never sent anywhere and never acts as a read
/// receipt or a claim about remote read state.
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(default)]
pub struct StoredReadPosition {
    /// Store ordering: `created_at`, then the message id's JSON encoding.
    pub created_at: i64,
    pub transport: String,
    pub value: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(default)]
pub struct Config {
    pub version: u32,
    /// `None` follows the detected terminal background.
    pub theme: Option<String>,
    pub compact_sidebar: bool,
    #[serde(default = "default_true")]
    pub wrap_composer: bool,
    /// Local display labels keyed by canonical participant identity.
    pub nicknames: HashMap<String, String>,
    /// Local conversation titles keyed by canonical conversation identity. Used by
    /// the sidebar's Rename action for group chats, which have no participant to
    /// nickname.
    pub titles: HashMap<String, String>,
    /// Conversations closed locally, keyed by canonical conversation identity. The
    /// messages are untouched; the chat is only hidden from the list.
    pub hidden: Vec<String>,
    /// Local read positions keyed by canonical conversation key. Missing keys and
    /// unknown keys are harmless: an unread count simply falls back to no state.
    pub read_positions: HashMap<String, StoredReadPosition>,
}

impl Default for Config {
    fn default() -> Self {
        Self {
            version: 1,
            theme: None,
            compact_sidebar: false,
            wrap_composer: true,
            nicknames: HashMap::new(),
            titles: HashMap::new(),
            hidden: Vec::new(),
            read_positions: HashMap::new(),
        }
    }
}

impl Config {
    pub fn path() -> PathBuf {
        if let Some(directory) = std::env::var_os("XDG_CONFIG_HOME") {
            return PathBuf::from(directory).join("bloom/tui.json");
        }
        #[cfg(windows)]
        if let Some(directory) = std::env::var_os("APPDATA") {
            return PathBuf::from(directory).join("Bloom/tui.json");
        }
        std::env::var_os("HOME")
            .map(PathBuf::from)
            .unwrap_or_else(|| PathBuf::from("."))
            .join(".config/bloom/tui.json")
    }

    /// Missing or invalid preferences never prevent the chat client from starting.
    /// A warning is returned for invalid files so the UI can explain the fallback.
    pub fn load(path: &Path) -> (Self, Option<String>) {
        let bytes = match fs::read(path) {
            Ok(bytes) => bytes,
            Err(error) if error.kind() == io::ErrorKind::NotFound => {
                return (Self::default(), None);
            }
            Err(error) => {
                return (
                    Self::default(),
                    Some(format!(
                        "Could not read local settings; defaults loaded: {error}"
                    )),
                );
            }
        };
        let mut config = match serde_json::from_slice::<Self>(&bytes) {
            Ok(config) => config,
            Err(error) => {
                return (
                    Self::default(),
                    Some(format!("Invalid local settings; defaults loaded: {error}")),
                );
            }
        };
        if config.version != 1 {
            return (
                Self::default(),
                Some(format!(
                    "Unsupported local settings version {}; defaults loaded.",
                    config.version
                )),
            );
        }
        // An unusable theme falls back to automatic, but it must not skip the
        // nickname migration and validation below: a settings file can carry
        // both problems, and returning here left old-form keys unmigrated and
        // invalid nicknames in memory. Keep the warning and merge it with the
        // nickname warning at the end.
        let theme_warning = if config
            .theme
            .as_deref()
            .is_some_and(|theme| !matches!(theme, "dark" | "light"))
        {
            config.theme = None;
            Some("Invalid local theme preference; using automatic theme.".to_owned())
        } else {
            None
        };
        // A nickname saved under an already-stable key wins; one saved under an
        // older form of the same identity only fills the gap.
        let mut nickname_entries: Vec<_> = config
            .nicknames
            .drain()
            .map(|(key, nickname)| (normalize_nickname_key(&key), key, nickname))
            .collect();
        nickname_entries.sort_by(|left, right| {
            (left.0 != left.1, &left.1).cmp(&(right.0 != right.1, &right.1))
        });
        for (key, _, nickname) in nickname_entries {
            config.nicknames.entry(key).or_insert(nickname);
        }
        let original_count = config.nicknames.len();
        config
            .nicknames
            .retain(|_, nickname| valid_nickname(nickname));
        let nickname_warning = (config.nicknames.len() != original_count)
            .then(|| "Invalid local nicknames were ignored.".to_owned());
        let warning = match (theme_warning, nickname_warning) {
            (Some(theme), Some(nicknames)) => Some(format!("{theme} {nicknames}")),
            (theme, nicknames) => theme.or(nicknames),
        };
        (config, warning)
    }

    /// Write through an exclusive, private temporary file, then atomically replace
    /// the target. A stale temp file cannot weaken permissions or block future saves.
    pub fn save(&self, path: &Path) -> io::Result<()> {
        let directory = path.parent().unwrap_or_else(|| Path::new("."));
        fs::create_dir_all(directory)?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            fs::set_permissions(directory, fs::Permissions::from_mode(0o700))?;
        }

        let file_name = path
            .file_name()
            .and_then(|name| name.to_str())
            .unwrap_or("tui.json");
        let mut temporary_path = None;
        let mut temporary_file = None;
        for _ in 0..16 {
            let sequence = TEMP_FILE_SEQUENCE.fetch_add(1, Ordering::Relaxed);
            let candidate = directory.join(format!(
                ".{file_name}.{}.{}.tmp",
                std::process::id(),
                sequence
            ));
            let mut options = OpenOptions::new();
            options.write(true).create_new(true);
            #[cfg(unix)]
            {
                use std::os::unix::fs::OpenOptionsExt;
                options.mode(0o600);
            }
            match options.open(&candidate) {
                Ok(file) => {
                    temporary_path = Some(candidate);
                    temporary_file = Some(file);
                    break;
                }
                Err(error) if error.kind() == io::ErrorKind::AlreadyExists => continue,
                Err(error) => return Err(error),
            }
        }
        let temporary_path = temporary_path.ok_or_else(|| {
            io::Error::new(
                io::ErrorKind::AlreadyExists,
                "could not allocate a unique settings temp file",
            )
        })?;
        let mut temporary_file = temporary_file.expect("temp path and file are created together");

        let result = (|| {
            serde_json::to_writer_pretty(&mut temporary_file, self).map_err(io::Error::other)?;
            temporary_file.write_all(b"\n")?;
            temporary_file.sync_all()?;
            drop(temporary_file);
            fs::rename(&temporary_path, path)?;
            if let Ok(directory) = File::open(directory) {
                let _ = directory.sync_all();
            }
            Ok(())
        })();
        if result.is_err() {
            let _ = fs::remove_file(temporary_path);
        }
        result
    }
}

/// The exact phone number a bare (scheme-less) handle names: digits and an
/// optional leading `+`, with display punctuation removed. `None` for anything
/// else. A missing `+` or country code is never supplied.
pub fn bare_phone_number(value: &str) -> Option<String> {
    let mut number = String::new();
    for (index, character) in value.chars().enumerate() {
        if character.is_ascii_digit() || (character == '+' && index == 0) {
            number.push(character);
        } else if !character.is_whitespace() && !"().-".contains(character) {
            return None;
        }
    }
    number
        .chars()
        .any(|character| character.is_ascii_digit())
        .then_some(number)
}

fn normalize_nickname_key(key: &str) -> String {
    if let Some(value) = key.strip_prefix("opaque:") {
        return bare_phone_number(value)
            .map(|number| format!("tel:{number}"))
            .unwrap_or_else(|| key.to_owned());
    }
    let Some(value) = key.strip_prefix("tel:") else {
        return key.to_owned();
    };
    let valid = value.chars().any(|character| character.is_ascii_digit())
        && value.chars().all(|character| {
            character.is_ascii_digit()
                || character == '+'
                || character.is_whitespace()
                || "().-".contains(character)
        });
    if !valid {
        return key.to_owned();
    }
    format!(
        "tel:{}",
        value
            .chars()
            .filter(|character| !character.is_whitespace() && !"().-".contains(*character))
            .collect::<String>()
    )
}

pub fn valid_nickname(value: &str) -> bool {
    let value = value.trim();
    !value.is_empty() && value.chars().count() <= 80 && !value.chars().any(char::is_control)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn defaults_roundtrip_and_invalid_files_fall_back() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("settings.json");
        assert_eq!(Config::load(&path), (Config::default(), None));

        let mut config = Config {
            theme: Some("light".into()),
            compact_sidebar: true,
            ..Config::default()
        };
        config
            .nicknames
            .insert("email:person@example.test".into(), "Maya".into());
        config.save(&path).unwrap();
        assert_eq!(Config::load(&path), (config, None));

        fs::write(&path, b"{").unwrap();
        let (fallback, warning) = Config::load(&path);
        assert_eq!(fallback, Config::default());
        assert!(warning.is_some());
    }

    #[test]
    fn composer_wrap_preference_persists_and_old_configs_default_on() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("settings.json");
        fs::write(&path, r#"{"version":1}"#).unwrap();
        let (old_config, warning) = Config::load(&path);
        assert!(warning.is_none());
        assert!(old_config.wrap_composer);

        let config = Config {
            wrap_composer: false,
            ..Config::default()
        };
        config.save(&path).unwrap();
        assert_eq!(Config::load(&path), (config, None));
    }

    #[test]
    fn unsupported_version_and_invalid_theme_are_handled_safely() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("settings.json");
        fs::write(&path, r#"{"version":99}"#).unwrap();
        let (fallback, warning) = Config::load(&path);
        assert_eq!(fallback, Config::default());
        assert!(warning.unwrap().contains("Unsupported"));

        fs::write(&path, r#"{"version":1,"theme":"solarized"}"#).unwrap();
        let (config, warning) = Config::load(&path);
        assert_eq!(config.theme, None);
        assert!(warning.unwrap().contains("theme"));
    }

    #[test]
    fn an_invalid_theme_still_migrates_nicknames_and_drops_invalid_ones() {
        // One settings file can carry an unusable theme and nickname problems at
        // the same time. Falling back on the theme must not short-circuit the
        // migration and validation that follow it.
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("settings.json");
        fs::write(
            &path,
            r#"{"version":1,"theme":"solarized","nicknames":{
                "tel:+1 (555) 000-0009":"Maya",
                "tel:+15550000010":"   "
            }}"#,
        )
        .unwrap();

        let (config, warning) = Config::load(&path);
        assert_eq!(
            config.theme, None,
            "an unknown theme falls back to automatic"
        );
        assert_eq!(
            config.nicknames.get("tel:+15550000009").map(String::as_str),
            Some("Maya"),
            "a nickname saved under an older key form must still migrate"
        );
        assert!(
            !config.nicknames.contains_key("tel:+15550000010"),
            "an invalid nickname must still be dropped"
        );
        let warning = warning.expect("both problems must be reported");
        assert!(warning.contains("theme"), "{warning}");
        assert!(warning.contains("nicknames"), "{warning}");
    }

    #[test]
    fn formatted_phone_nickname_keys_migrate_to_stable_identity() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("settings.json");
        fs::write(
            &path,
            r#"{"version":1,"nicknames":{"tel:+1 (555) 000-0009":"Maya"}}"#,
        )
        .unwrap();
        let (config, warning) = Config::load(&path);
        assert_eq!(warning, None);
        assert_eq!(
            config.nicknames.get("tel:+15550000009").map(String::as_str),
            Some("Maya")
        );
    }

    #[test]
    fn a_bare_number_nickname_carries_over_unless_its_tel_form_has_one() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("settings.json");
        fs::write(
            &path,
            r#"{"version":1,"nicknames":{
                "opaque:+15550000031":"Bare only",
                "opaque:+15550000032":"Bare loses",
                "tel:+15550000032":"Tel wins",
                "opaque:15550000033":"No plus",
                "opaque:chat-1":"Not a number"
            }}"#,
        )
        .unwrap();
        let (config, warning) = Config::load(&path);
        assert_eq!(warning, None);
        let get = |key: &str| config.nicknames.get(key).map(String::as_str);
        assert_eq!(get("tel:+15550000031"), Some("Bare only"));
        assert_eq!(get("tel:+15550000032"), Some("Tel wins"));
        // Exact only: the number without `+` is its own identity.
        assert_eq!(get("tel:15550000033"), Some("No plus"));
        assert_eq!(get("tel:+15550000033"), None);
        assert_eq!(get("opaque:chat-1"), Some("Not a number"));
        assert_eq!(config.nicknames.len(), 4);
    }

    #[test]
    fn bare_phone_numbers_are_exact() {
        assert_eq!(
            bare_phone_number("+1 (555) 000-0001").as_deref(),
            Some("+15550000001")
        );
        assert_eq!(
            bare_phone_number("15550000001").as_deref(),
            Some("15550000001")
        );
        for not_a_number in ["", "+", "1+5550000001", "+1555x0000001", "chat-1"] {
            assert_eq!(bare_phone_number(not_a_number), None, "{not_a_number}");
        }
    }

    #[test]
    fn nickname_validation_rejects_empty_controls_and_overlong_values() {
        assert!(valid_nickname("Maya"));
        assert!(!valid_nickname("  "));
        assert!(!valid_nickname("line\nbreak"));
        assert!(!valid_nickname(&"x".repeat(81)));
    }

    #[test]
    fn configs_without_read_positions_load_with_an_empty_map() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("settings.json");
        fs::write(
            &path,
            r#"{"version":1,"titles":{"openbubbles|chat":"Maya"}}"#,
        )
        .unwrap();
        let (config, warning) = Config::load(&path);
        assert_eq!(warning, None);
        assert!(config.read_positions.is_empty());
        assert_eq!(
            config.titles.get("openbubbles|chat").map(String::as_str),
            Some("Maya")
        );
    }

    #[test]
    fn read_positions_roundtrip_through_a_saved_config() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("settings.json");
        let mut config = Config::default();
        config.read_positions.insert(
            "openbubbles|chat".into(),
            StoredReadPosition {
                created_at: 42,
                transport: "openbubbles".into(),
                value: "message-7".into(),
            },
        );
        config.save(&path).unwrap();
        assert_eq!(Config::load(&path), (config, None));
    }

    #[test]
    fn unknown_read_position_keys_are_kept_without_disturbing_the_config() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("settings.json");
        fs::write(
            &path,
            r#"{"version":1,"read_positions":{"not-a-known-key":{"created_at":7,"transport":"x","value":"y"}}}"#,
        )
        .unwrap();
        let (config, warning) = Config::load(&path);
        assert_eq!(warning, None);
        assert_eq!(config.version, 1);
        assert!(config.read_positions.contains_key("not-a-known-key"));
    }

    #[cfg(unix)]
    #[test]
    fn saves_private_config_files() {
        use std::os::unix::fs::PermissionsExt;
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("settings.json");
        Config::default().save(&path).unwrap();
        assert_eq!(
            fs::metadata(path).unwrap().permissions().mode() & 0o777,
            0o600
        );
    }
}
