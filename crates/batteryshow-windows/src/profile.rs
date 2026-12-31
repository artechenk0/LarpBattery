//! The normal profile saves metadata and preferences, never charge history.
use batteryshow_core::devices::{Device, Identity, Kind, Preferences, Registry, Transport};
use serde::{Deserialize, Serialize};
use std::{
    collections::VecDeque,
    fs::{self, File, OpenOptions},
    io::{self, Write},
    path::{Path, PathBuf},
    time::{SystemTime, UNIX_EPOCH},
};

const LOG_SIZE: u64 = 1024 * 1024;
const CONFIG: &str = "settings.json";

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(default, rename_all = "camelCase")]
pub struct General {
    pub startup: bool,
    pub logging: bool,
}

impl Default for General {
    fn default() -> Self {
        Self {
            startup: true,
            logging: true,
        }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
struct Entry {
    id: String,
    name: String,
    kind: String,
    bluetooth: bool,
    alias: String,
    #[serde(default)]
    removed: bool,
    taskbar: bool,
    alerts: bool,
}

pub fn kind_name(kind: Kind) -> &'static str {
    match kind {
        Kind::Mouse => "mouse",
        Kind::Headphones => "headphones",
        Kind::Keyboard => "keyboard",
        Kind::Gamepad => "gamepad",
    }
}

impl From<&Device> for Entry {
    fn from(device: &Device) -> Self {
        let identity = device.identity();
        let preferences = device.preferences();
        Self {
            id: identity.id.clone(),
            name: identity.name.clone(),
            kind: kind_name(identity.kind).into(),
            bluetooth: identity.transport == Transport::Bluetooth,
            alias: preferences.alias.clone(),
            removed: preferences.removed,
            taskbar: preferences.taskbar,
            alerts: preferences.alerts,
        }
    }
}

#[derive(Default, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub struct Settings {
    general: General,
    devices: Vec<Entry>,
}

pub fn valid_alias(name: &str) -> bool {
    name.chars().count() <= 64 && !name.chars().any(char::is_control)
}

impl Settings {
    pub fn from_devices(general: &General, devices: &Registry) -> Self {
        Self {
            general: general.clone(),
            devices: devices.ordered().into_iter().map(Entry::from).collect(),
        }
    }

    pub fn restore(self) -> (General, Registry) {
        let mut registry = Registry::default();
        for entry in self.devices {
            let kind = match entry.kind.as_str() {
                "mouse" => Kind::Mouse,
                "keyboard" => Kind::Keyboard,
                "headphones" => Kind::Headphones,
                "gamepad" => Kind::Gamepad,
                _ => continue,
            };
            if entry.id.is_empty()
                || entry.name.is_empty()
                || !valid_alias(&entry.alias)
                || entry
                    .id
                    .chars()
                    .chain(entry.name.chars())
                    .any(char::is_control)
            {
                continue;
            }
            let identity = Identity {
                id: entry.id,
                name: entry.name,
                kind,
                transport: if entry.bluetooth {
                    Transport::Bluetooth
                } else {
                    Transport::Radio
                },
            };
            registry.remember(
                identity,
                Preferences {
                    alias: entry.alias,
                    removed: entry.removed,
                    taskbar: entry.taskbar,
                    alerts: entry.alerts,
                },
            );
        }
        (self.general, registry)
    }
}

/// No path, filesystem or registry lookup is required to construct the demo.
pub enum Storage {
    Memory(VecDeque<String>),
    Local(PathBuf),
    Unavailable,
}

impl Storage {
    pub fn memory() -> Self {
        Self::Memory(VecDeque::new())
    }

    pub fn load(root: &Path) -> io::Result<(Self, Settings, bool)> {
        fs::create_dir_all(root)?;
        let file = root.join(CONFIG);
        let mut corrupt = false;
        let settings = match File::open(&file) {
            Ok(input) => {
                if input.metadata()?.len() > 4 * 1024 * 1024 {
                    return Err(io::Error::other("Settings file is too large."));
                }
                match serde_json::from_reader(input) {
                    Ok(value) => value,
                    Err(error) if error.is_io() => return Err(error.into()),
                    Err(_) => {
                        // Never overwrite malformed data or assume the user opted into
                        // startup when their saved choice is unreadable.
                        let backup = root.join(format!("settings-{}.invalid", epoch().as_nanos()));
                        fs::rename(&file, backup)?;
                        corrupt = true;
                        let mut defaults = Settings::default();
                        defaults.general.startup = false;
                        defaults
                    }
                }
            }
            Err(error) if error.kind() == io::ErrorKind::NotFound => Settings::default(),
            Err(error) => return Err(error),
        };
        Ok((Self::Local(root.to_owned()), settings, corrupt))
    }

    pub fn save(&self, settings: &Settings) -> io::Result<()> {
        let root = match self {
            Self::Memory(_) => return Ok(()),
            Self::Unavailable => return Err(io::Error::other("Profile is unavailable.")),
            Self::Local(path) => path,
        };
        let temp = root.join("settings.json.tmp");
        let mut file = File::create(&temp)?;
        serde_json::to_writer_pretty(&mut file, settings)?;
        file.write_all(b"\n")?;
        file.sync_all()?;
        drop(file);
        fs::rename(temp, root.join(CONFIG))
    }

    pub fn log(&mut self, enabled: bool, message: &str) -> io::Result<()> {
        if !enabled {
            return Ok(());
        }
        let line = format!(
            "{} {}\n",
            epoch().as_millis(),
            message.replace(['\n', '\r'], " ")
        );
        match self {
            Self::Memory(rows) => {
                if rows.len() == 128 {
                    rows.pop_front();
                }
                rows.push_back(line);
                Ok(())
            }
            Self::Local(root) => {
                let path = root.join("batteryshow.log");
                if fs::metadata(&path).is_ok_and(|info| info.len() >= LOG_SIZE) {
                    fs::rename(&path, root.join("batteryshow.previous.log"))?;
                }
                OpenOptions::new()
                    .create(true)
                    .append(true)
                    .open(path)?
                    .write_all(line.as_bytes())
            }
            Self::Unavailable => Err(io::Error::other("Profile is unavailable.")),
        }
    }
}

pub fn epoch() -> std::time::Duration {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;
    use batteryshow_core::devices::{Level, Link, Observation, Power};

    #[test]
    fn atomic_preferences_roundtrip_and_corruption_recovery() -> io::Result<()> {
        let root = std::env::temp_dir().join(format!(
            "batteryshow-test-{}-{}",
            std::process::id(),
            epoch().as_nanos()
        ));
        let (mut storage, settings, _) = Storage::load(&root)?;
        let (mut general, mut devices) = settings.restore();
        assert!(general.startup && general.logging);
        let identity = Identity {
            id: "bluetooth:42".into(),
            name: "Twin".into(),
            kind: Kind::Mouse,
            transport: Transport::Bluetooth,
        };
        devices.observe(
            identity,
            Observation::Online(Level::new(73, false), Power::Charging),
            epoch(),
        );
        let prefs = Preferences {
            alias: "Моя мышка".into(),
            removed: true,
            taskbar: false,
            alerts: true,
        };
        devices.configure("bluetooth:42", prefs.clone());
        storage.save(&Settings::from_devices(&general, &devices))?;
        general.logging = false;
        storage.save(&Settings::from_devices(&general, &devices))?;
        let (_, settings, corrupt) = Storage::load(&root)?;
        assert!(!corrupt);
        let (restored, registry) = settings.restore();
        assert_eq!(general, restored);
        let saved = registry.get("bluetooth:42").expect("registered");
        assert_eq!(saved.preferences(), &prefs);
        assert_eq!(saved.link(), Link::Offline);
        assert_eq!(saved.updated(), None);
        storage.log(false, "not persisted")?;
        let log = root.join("batteryshow.log");
        assert!(!log.exists());
        storage.log(true, "first line")?;
        File::options().write(true).open(&log)?.set_len(LOG_SIZE)?;
        storage.log(true, "after rotation")?;
        assert!(root.join("batteryshow.previous.log").exists());
        assert!(fs::read_to_string(&log)?.contains("after rotation"));
        fs::write(root.join(CONFIG), b"malformed")?;
        let (_, settings, corrupt) = Storage::load(&root)?;
        assert!(corrupt);
        assert!(!settings.general.startup);
        assert!(fs::read_dir(&root)?
            .flatten()
            .any(|e| e.file_name().to_string_lossy().ends_with(".invalid")));
        fs::remove_dir_all(root)
    }
}
