//! Settings, kept in `%APPDATA%\Ricochet\config.toml`.
//!
//! A mistake in the file never stops Ricochet: it is reported, and the last
//! working settings stay in use.

use std::fs;
use std::io;
use std::path::PathBuf;
use std::time::SystemTime;

use ricochet_core::{CursorKind, Mode, ShellKind};
use toml_edit::{DocumentMut, Item, TableLike, Value};

use crate::screen::Theme;
use crate::themes::PRESETS;

const TEMPLATE: &str = include_str!("config.toml");
/// Raised only when the meaning of a setting changes, along with code to read the old one.
const VERSION: i64 = 1;

#[derive(Debug, Clone, PartialEq)]
pub struct Config {
    pub shell: ShellKind,
    pub mode: Mode,
    pub scrollback: usize,
    pub confirm_close: bool,
    pub font: String,
    pub points: f32,
    /// The name of the theme the colours started from.
    pub theme_name: String,
    pub theme: Theme,
    pub cursor: CursorKind,
    /// The margin around the text.
    pub padding: f32,
}

impl Default for Config {
    fn default() -> Self {
        Self {
            shell: ShellKind::PowerShell,
            mode: Mode::Suggest,
            scrollback: 10_000,
            confirm_close: true,
            font: "Cascadia Mono".into(),
            points: 12.0,
            theme_name: "ricochet".into(),
            theme: Theme::default(),
            cursor: CursorKind::Block,
            padding: 8.0,
        }
    }
}

impl Config {
    fn parse(text: &str) -> Result<Self, String> {
        let doc: DocumentMut = text.parse().map_err(|e: toml_edit::TomlError| e.to_string())?;
        let newer = doc.get("version").and_then(Item::as_integer).is_some_and(|v| v > VERSION);
        let mut config = Self::default();
        // First, because `colors` changes parts of it.
        if let Some(item) = doc.get("theme") {
            let names: Vec<_> = PRESETS.iter().map(|preset| (preset.0, preset.0)).collect();
            match choice("theme", item, &names) {
                Ok(name) => {
                    config.theme = Theme::named(name).expect("a known name");
                    config.theme_name = name.into();
                }
                // A newer version may have more themes.
                Err(_) if newer => {}
                Err(mistake) => return Err(mistake),
            }
        }
        for (key, item) in doc.iter() {
            match key {
                "version" | "theme" => {}
                "cursor" => {
                    config.cursor = choice(
                        key,
                        item,
                        &[
                            ("block", CursorKind::Block),
                            ("bar", CursorKind::Bar),
                            ("underline", CursorKind::Underline),
                        ],
                    )?;
                }
                "padding" => {
                    let padding = item.as_integer().filter(|n| (0..=64).contains(n));
                    config.padding =
                        padding.ok_or("`padding` must be a whole number from 0 to 64.")? as f32;
                }
                "shell" => {
                    config.shell = choice(
                        key,
                        item,
                        &[
                            ("powershell", ShellKind::PowerShell),
                            ("cmd", ShellKind::Cmd),
                            ("bash", ShellKind::Bash),
                        ],
                    )?;
                }
                "smart_run" => {
                    config.mode = choice(
                        key,
                        item,
                        &[("suggest", Mode::Suggest), ("auto", Mode::Auto), ("off", Mode::Off)],
                    )?;
                }
                "scrollback" => {
                    let lines = item.as_integer().and_then(|n| usize::try_from(n).ok());
                    config.scrollback = lines
                        .filter(|n| *n <= 1_000_000)
                        .ok_or("`scrollback` must be a whole number up to 1000000.")?;
                }
                "confirm_close" => {
                    config.confirm_close =
                        item.as_bool().ok_or("`confirm_close` must be true or false.")?;
                }
                "font" => config.read_font(table(key, item)?, newer)?,
                "colors" => config.read_colors(table(key, item)?, newer)?,
                // A newer version may have added settings; only point out typos.
                _ if newer => {}
                _ => return Err(format!("`{key}` is not a setting.")),
            }
        }
        Ok(config)
    }

    fn read_font(&mut self, table: &dyn TableLike, newer: bool) -> Result<(), String> {
        for (key, item) in table.iter() {
            match key {
                "family" => {
                    self.font =
                        item.as_str().ok_or("`font.family` must be a name in quotes.")?.into();
                }
                "size" => {
                    let size = item.as_float().or_else(|| item.as_integer().map(|n| n as f64));
                    self.points = size
                        .filter(|s| (6.0..=48.0).contains(s))
                        .ok_or("`font.size` must be from 6 to 48.")?
                        as f32;
                }
                _ if newer => {}
                _ => return Err(format!("`font.{key}` is not a setting.")),
            }
        }
        Ok(())
    }

    fn read_colors(&mut self, table: &dyn TableLike, newer: bool) -> Result<(), String> {
        for (key, item) in table.iter() {
            let theme = &mut self.theme;
            match key {
                "background" => theme.background = color(key, item.as_value())?,
                "foreground" => theme.foreground = color(key, item.as_value())?,
                "selection" => theme.selection = color(key, item.as_value())?,
                "cursor" => theme.cursor = Some(color(key, item.as_value())?),
                "cmd" => theme.shells[0] = color(key, item.as_value())?,
                "powershell" => theme.shells[1] = color(key, item.as_value())?,
                "bash" => theme.shells[2] = color(key, item.as_value())?,
                "palette" => {
                    let list = item.as_array().filter(|a| a.len() == 16);
                    let list = list.ok_or("`colors.palette` must be a list of 16 colours.")?;
                    for (slot, value) in theme.palette.iter_mut().zip(list) {
                        *slot = color(key, Some(value))?;
                    }
                }
                _ if newer => {}
                _ => return Err(format!("`colors.{key}` is not a setting.")),
            }
        }
        Ok(())
    }
}

fn choice<T: Copy>(key: &str, item: &Item, options: &[(&str, T)]) -> Result<T, String> {
    let chosen = item.as_str().and_then(|s| options.iter().find(|(name, _)| *name == s));
    chosen.map(|(_, value)| *value).ok_or_else(|| {
        let names: Vec<_> = options.iter().map(|(name, _)| format!("\"{name}\"")).collect();
        format!("`{key}` must be one of {}.", names.join(", "))
    })
}

fn table<'a>(key: &str, item: &'a Item) -> Result<&'a dyn TableLike, String> {
    item.as_table_like().ok_or_else(|| format!("`{key}` must be a section, written [{key}]."))
}

fn color(key: &str, value: Option<&Value>) -> Result<u32, String> {
    value
        .and_then(Value::as_str)
        .and_then(|s| s.strip_prefix('#'))
        .filter(|hex| hex.len() == 6)
        .and_then(|hex| u32::from_str_radix(hex, 16).ok())
        .ok_or_else(|| format!("`colors.{key}` needs colours written like \"#ff8a4c\"."))
}

/// The settings file.
pub struct Store {
    path: Option<PathBuf>,
    modified: Option<SystemTime>,
}

impl Store {
    pub fn open() -> Self {
        let path = std::env::var_os("RICOCHET_CONFIG").map(PathBuf::from).or_else(|| {
            let roaming = std::env::var_os("APPDATA")?;
            Some(PathBuf::from(roaming).join("Ricochet").join("config.toml"))
        });
        Self { path, modified: None }
    }

    /// Reads the file if it changed since the last call. `None` means it did not.
    pub fn changed(&mut self) -> Option<Result<Config, String>> {
        let path = self.path.as_ref()?;
        let modified = fs::metadata(path).and_then(|m| m.modified()).ok()?;
        if self.modified.replace(modified) == Some(modified) {
            return None;
        }
        Some(match fs::read_to_string(path) {
            Ok(text) => Config::parse(text.trim_start_matches('\u{feff}'))
                .map_err(|e| format!("{e}\n\nThe file is {}", path.display())),
            Err(e) => Err(format!("{} could not be read: {e}", path.display())),
        })
    }

    /// The file, created with explanations if there is none yet.
    pub fn ensure(&self) -> io::Result<PathBuf> {
        let path = self.path.clone().ok_or(io::ErrorKind::NotFound)?;
        if !path.exists() {
            if let Some(dir) = path.parent() {
                fs::create_dir_all(dir)?;
            }
            fs::write(&path, TEMPLATE.replace("\r\n", "\n").replace('\n', "\r\n"))?;
        }
        Ok(path)
    }

    /// Saves one setting, keeping everything else in the file, comments too.
    /// A file with a mistake in it is left for its owner to fix.
    pub fn set(&mut self, section: Option<&str>, key: &str, value: impl Into<Value>) {
        let _ = self.change(section, key, Some(value.into()));
    }

    /// Reads the file whether or not it changed.
    pub fn read(&mut self) -> Result<Config, String> {
        self.modified = None;
        self.changed().unwrap_or_else(|| Ok(Config::default()))
    }

    /// As `set`, but reports failure. No value removes the setting.
    pub fn change(
        &mut self,
        section: Option<&str>,
        key: &str,
        value: Option<Value>,
    ) -> io::Result<()> {
        let path = self.ensure()?;
        let text = fs::read_to_string(&path)?;
        let mut doc: DocumentMut =
            text.parse().map_err(|_| io::Error::from(io::ErrorKind::InvalidData))?;
        let item = match section {
            Some(section) => {
                let item = doc.entry(section).or_insert(toml_edit::table());
                let table = item.as_table_like_mut().ok_or(io::ErrorKind::InvalidData)?;
                table.entry(key).or_insert(Item::None)
            }
            None => doc.entry(key).or_insert(Item::None),
        };
        match value {
            None => *item = Item::None,
            Some(mut value) => {
                // Keeps a comment that follows the old value.
                if let Some(old) = item.as_value() {
                    *value.decor_mut() = old.decor().clone();
                }
                *item = Item::Value(value);
            }
        }
        // Written beside the file and moved over it, so a crash cannot leave half a file.
        let temporary = path.with_extension("tmp");
        fs::write(&temporary, doc.to_string())?;
        fs::rename(&temporary, &path)?;
        self.modified = fs::metadata(&path).and_then(|m| m.modified()).ok();
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn template_holds_the_defaults() {
        assert_eq!(Config::parse(TEMPLATE).unwrap(), Config::default());
        assert_eq!(Config::parse("").unwrap(), Config::default());
        // The commented-out examples must work too.
        let enabled: String = TEMPLATE
            .lines()
            .map(|l| l.strip_prefix("#~ ").unwrap_or(l).to_owned() + "\n")
            .collect();
        let config = Config::parse(&enabled).unwrap();
        assert_eq!(config.theme.palette, Theme::default().palette);
        assert!(PRESETS.iter().all(|preset| TEMPLATE.contains(preset.0)), "themes are listed");
    }

    #[test]
    fn mistakes_are_explained() {
        for (text, word) in [
            ("shell = \"zsh\"", "\"bash\""),
            ("fnot = 1", "`fnot`"),
            ("[font]\nsize = 400", "48"),
            ("font = 3", "[font]"),
            ("[colors]\nbackground = \"red\"", "#ff8a4c"),
            ("[colors]\npalette = [\"#000000\"]", "16"),
            ("scrollback = -1", "whole number"),
            ("theme = \"nrod\"", "\"nord\""),
            ("shell = ", "line 1"),
        ] {
            let error = Config::parse(text).unwrap_err();
            assert!(error.contains(word), "{text}: {error}");
        }
    }

    #[test]
    fn newer_files_still_load() {
        let config = Config::parse("version = 9\nnew = 1\nsmart_run = \"auto\"\n[font]\nx = 1");
        assert_eq!(config.unwrap().mode, Mode::Auto);
    }

    #[test]
    fn saving_keeps_the_rest() {
        let dir = std::env::temp_dir().join(format!("ricochet-config-{}", std::process::id()));
        let path = dir.join("config.toml");
        let mut store = Store { path: Some(path.clone()), modified: None };
        assert!(store.changed().is_none(), "no file yet");
        store.set(None, "smart_run", "auto");
        store.set(Some("font"), "size", 15.0);
        assert!(store.changed().is_none(), "own changes are not news");
        let text = fs::read_to_string(&path).unwrap();
        assert!(text.contains("# suggest, auto or off") && text.contains("[colors]"), "{text}");
        let config = Config::parse(&text).unwrap();
        assert_eq!((config.mode, config.points), (Mode::Auto, 15.0));

        // As the Customise menu does when a theme replaces a colour.
        store.change(Some("colors"), "background", Some("#102030".into())).unwrap();
        assert_eq!(store.read().unwrap().theme.background, 0x102030);
        store.change(Some("colors"), "background", None).unwrap();
        store.set(None, "theme", "nord");
        let config = store.read().unwrap();
        assert_eq!(Some(config.theme), Theme::named("nord"));
        assert_eq!((config.theme_name.as_str(), config.points), ("nord", 15.0));

        fs::write(&path, "broken = ").unwrap();
        store.set(None, "smart_run", "off");
        assert_eq!(fs::read_to_string(&path).unwrap(), "broken = ");
        fs::remove_dir_all(dir).unwrap();
    }
}
