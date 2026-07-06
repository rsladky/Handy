//! Configuration schema and loader for Handy.
//!
//! Mirrors the `config.toml` shape documented in `DESIGN.md`. Every field has
//! a sane default so the app runs out of the box; [`Config::load_or_create`]
//! writes those defaults to disk on first run so the user has something to
//! edit.

use std::path::{Path, PathBuf};

use anyhow::{Context, Result};
use serde::{Deserialize, Serialize};

/// Top-level configuration, one section per subsystem.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Config {
    pub activation: Activation,
    pub camera: Camera,
    pub cursor: Cursor,
    pub gestures: Gestures,
    pub voice: Voice,
}

/// How the app transitions between Idle and Active (see `app`'s
/// `ActivationController`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ActivationMode {
    /// A global hotkey (or the dev stdin fallback) flips Active/Idle.
    Toggle,
    /// A held hand pose wakes the app; a sleep pose or timeout puts it back
    /// to Idle. Implemented in a later phase (vision).
    Gesture,
}

impl Default for ActivationMode {
    fn default() -> Self {
        ActivationMode::Toggle
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct Activation {
    pub mode: ActivationMode,
    pub hotkey: String,
    pub wake_pose: String,
}

impl Default for Activation {
    fn default() -> Self {
        Self {
            mode: ActivationMode::Toggle,
            hotkey: "Ctrl+Alt+Space".into(),
            wake_pose: "open_palm".into(),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct Camera {
    pub index: u32,
    pub width: u32,
    pub height: u32,
    pub fps: u32,
}

impl Default for Camera {
    fn default() -> Self {
        Self {
            index: 0,
            width: 640,
            height: 480,
            fps: 30,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct Cursor {
    pub sensitivity: f64,
    pub smoothing: f64,
    pub precision_scale: f64,
    pub clutch_required: bool,
}

impl Default for Cursor {
    fn default() -> Self {
        Self {
            sensitivity: 1.6,
            smoothing: 0.5,
            precision_scale: 0.35,
            clutch_required: true,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct Gestures {
    pub pinch_enter: f64,
    pub pinch_exit: f64,
    pub dwell_frames: u32,
}

impl Default for Gestures {
    fn default() -> Self {
        Self {
            pinch_enter: 0.35,
            pinch_exit: 0.5,
            dwell_frames: 3,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum VoiceMode {
    Command,
    Dictation,
}

impl Default for VoiceMode {
    fn default() -> Self {
        VoiceMode::Command
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct VoiceCommand {
    pub phrase: String,
    pub keys: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct Voice {
    pub enabled: bool,
    pub model: String,
    pub default_mode: VoiceMode,
    pub push_to_talk: bool,
    pub commands: Vec<VoiceCommand>,
}

impl Default for Voice {
    fn default() -> Self {
        Self {
            enabled: true,
            model: "base.en".into(),
            default_mode: VoiceMode::Command,
            push_to_talk: true,
            commands: vec![VoiceCommand {
                phrase: "undo".into(),
                keys: "Ctrl+Z".into(),
            }],
        }
    }
}

impl Config {
    /// Load config from `path`, failing if it doesn't exist or doesn't parse.
    pub fn load(path: &Path) -> Result<Self> {
        let text = std::fs::read_to_string(path)
            .with_context(|| format!("reading config file at {}", path.display()))?;
        let config: Config = toml::from_str(&text)
            .with_context(|| format!("parsing config file at {}", path.display()))?;
        Ok(config)
    }

    /// Load config from `path`, writing out the default config first if the
    /// file doesn't exist yet.
    pub fn load_or_create(path: &Path) -> Result<Self> {
        if path.exists() {
            return Self::load(path);
        }
        let config = Config::default();
        config.save(path)?;
        Ok(config)
    }

    /// Serialize and write this config to `path`, creating parent
    /// directories as needed.
    pub fn save(&self, path: &Path) -> Result<()> {
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent)
                .with_context(|| format!("creating config directory {}", parent.display()))?;
        }
        let text = toml::to_string_pretty(self).context("serializing config to TOML")?;
        std::fs::write(path, text)
            .with_context(|| format!("writing config file at {}", path.display()))?;
        Ok(())
    }
}

/// Resolve the default config path (`~/.config/handy/config.toml` on Linux,
/// platform equivalents elsewhere via [`directories::ProjectDirs`]),
/// falling back to `./config.toml` if the OS config directory can't be
/// determined.
pub fn default_config_path() -> PathBuf {
    directories::ProjectDirs::from("dev", "handy", "handy")
        .map(|dirs| dirs.config_dir().join("config.toml"))
        .unwrap_or_else(|| PathBuf::from("config.toml"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn default_config_round_trips_through_toml() {
        let config = Config::default();
        let text = toml::to_string_pretty(&config).unwrap();
        let parsed: Config = toml::from_str(&text).unwrap();
        assert_eq!(parsed.activation.mode, ActivationMode::Toggle);
        assert_eq!(parsed.voice.commands.len(), 1);
    }

    #[test]
    fn load_or_create_writes_defaults_then_loads_them_back() {
        let dir = std::env::temp_dir().join(format!("handy-config-test-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("config.toml");

        let created = Config::load_or_create(&path).unwrap();
        assert!(path.exists());

        let loaded = Config::load(&path).unwrap();
        assert_eq!(created.cursor.sensitivity, loaded.cursor.sensitivity);

        std::fs::remove_dir_all(&dir).ok();
    }
}
