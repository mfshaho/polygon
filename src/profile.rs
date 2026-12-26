use crate::{
    hid::Model,
    stick::{Pair, Settings},
};
use serde::{Deserialize, Serialize};
use std::{
    fs::{self, File},
    io::{self, Error, Read, Write},
    path::{Path, PathBuf},
};
const LIMIT: u64 = 65536;
#[derive(Clone, Copy, Debug, Default, Serialize, Deserialize, PartialEq, Eq)]
pub enum LightColor {
    #[default]
    Green,
    Blue,
    Purple,
    Red,
    Orange,
    White,
}
impl LightColor {
    pub const OPTIONS: [(Self, &'static str); 6] = [
        (Self::Green, "Green"),
        (Self::Blue, "Blue"),
        (Self::Purple, "Purple"),
        (Self::Red, "Red"),
        (Self::Orange, "Orange"),
        (Self::White, "White"),
    ];
    pub fn rgb(self) -> [u8; 3] {
        match self {
            Self::Green => [0, 255, 64],
            Self::Blue => [0, 95, 255],
            Self::Purple => [168, 0, 255],
            Self::Red => [255, 0, 0],
            Self::Orange => [255, 80, 0],
            Self::White => [255, 255, 255],
        }
    }
}
fn version() -> u8 {
    1
}
#[derive(Clone, Copy, Debug, Default, Serialize, Deserialize, PartialEq, Eq)]
pub enum TargetMode {
    #[default]
    Xbox,
    DS4,
}
impl TargetMode {
    pub fn name(self) -> &'static str {
        match self {
            Self::Xbox => "Xbox 360",
            Self::DS4 => "DualShock 4",
        }
    }
}
#[derive(Clone, Copy, Debug, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(try_from = "StoredActions")]
pub struct Actions {
    pub enabled: bool,
    pub hz: u32,
    pub mode: TargetMode,
    pub hide: bool,
}
// Accept previous libraries without silently starting a replacement target.
#[derive(Default, Deserialize)]
#[serde(default, deny_unknown_fields)]
struct StoredActions {
    enabled: bool,
    hz: u32,
    mode: Option<String>,
    hide: bool,
    #[serde(rename = "audio")]
    _audio: bool,
    #[serde(rename = "feedback")]
    _feedback: bool,
}
impl TryFrom<StoredActions> for Actions {
    type Error = &'static str;
    fn try_from(a: StoredActions) -> Result<Self, Self::Error> {
        let (mode, enabled) = match a.mode.as_deref() {
            Some("Xbox") => (TargetMode::Xbox, a.enabled),
            Some("DS4") => (TargetMode::DS4, a.enabled),
            Some("DualSense") | None => (TargetMode::Xbox, false),
            _ => return Err("Unknown output mode"),
        };
        Ok(Self {
            enabled,
            hz: a.hz,
            mode,
            hide: a.hide,
        })
    }
}
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct Profile {
    #[serde(default)]
    pub light_color: LightColor,
    #[serde(default)]
    pub actions: Actions,
    #[serde(default = "version")]
    pub version: u8,
    pub profile_name: String,
    pub controller_type: Model,
    pub left_stick: Settings,
    pub right_stick: Settings,
    #[serde(default)]
    pub linked: bool,
    #[serde(default)]
    pub device: Option<String>,
    #[serde(default)]
    pub game: Option<String>,
}
impl Default for Profile {
    fn default() -> Self {
        Self {
            light_color: LightColor::default(),
            actions: Actions::default(),
            version: 1,
            profile_name: "Polygon preview".into(),
            controller_type: Model::DualSense,
            left_stick: Settings::default(),
            right_stick: Settings::default(),
            linked: false,
            device: None,
            game: None,
        }
    }
}
fn valid_name(s: &str) -> bool {
    !s.trim().is_empty() && s.len() <= 128 && !s.chars().any(char::is_control)
}
impl Profile {
    pub fn compile(&self) -> Result<Pair, &'static str> {
        if !matches!(self.actions.hz, 0 | 250 | 500 | 1000)
            || self.controller_type != Model::DualSense && self.actions.hz != 0
            || self.controller_type == Model::DualSenseEdge && self.actions.hide
        {
            return Err("invalid profile output configuration");
        }
        if self.version != 1
            || !valid_name(&self.profile_name)
            || self.device.iter().chain(&self.game).any(|s| !valid_name(s))
        {
            return Err("invalid version or identifier");
        }
        if self.linked && copy_tuning(&self.left_stick, &self.right_stick) != self.left_stick {
            return Err("linked controls disagree");
        }
        Ok(Pair(
            self.left_stick.compile()?,
            self.right_stick.compile()?,
        ))
    }
    pub fn matches(&self, model: Model, device: Option<&str>, game: Option<&str>) -> bool {
        self.controller_type == model
            && self.device.as_deref().is_none_or(|s| Some(s) == device)
            && self.game.as_deref().is_none_or(|s| Some(s) == game)
    }
    /// Linked edits never transfer physical calibration between sticks.
    pub fn edit(&mut self, right: bool, settings: Settings) -> Result<(), &'static str> {
        let mut next = self.clone();
        let (chosen, other) = if right {
            (&mut next.right_stick, &mut next.left_stick)
        } else {
            (&mut next.left_stick, &mut next.right_stick)
        };
        *chosen = settings;
        if self.linked {
            *other = copy_tuning(other, chosen)
        }
        next.compile()?;
        *self = next;
        Ok(())
    }
    pub fn parse(bytes: &[u8]) -> io::Result<Self> {
        if bytes.len() > LIMIT as usize {
            return Err(Error::other("profile over 64 KiB"));
        }
        let p: Self = serde_json::from_slice(bytes)?;
        p.compile().map_err(Error::other)?;
        Ok(p)
    }
    pub fn load(path: &Path) -> io::Result<Self> {
        let mut buf = Vec::new();
        File::open(path)?.take(LIMIT + 1).read_to_end(&mut buf)?;
        Self::parse(&buf)
    }
    pub fn save(&self, path: &Path) -> io::Result<()> {
        self.compile().map_err(Error::other)?;
        let bytes = serde_json::to_vec_pretty(self)?;
        let tmp = sibling(path, ".tmp");
        let mut out = File::create_new(&tmp)?;
        let result = (|| {
            out.write_all(&bytes)?;
            out.sync_all()?;
            drop(out);
            if path.try_exists()? {
                // Preserve the last known valid version, never replace a corrupt original.
                let old = Self::load(path)?;
                let backup = sibling(path, ".bak");
                let staging = sibling(path, ".bak.tmp");
                let mut f = File::create_new(&staging)?;
                let written = (|| {
                    f.write_all(&serde_json::to_vec_pretty(&old)?)?;
                    f.sync_all()?;
                    drop(f);
                    fs::rename(&staging, &backup)
                })();
                if written.is_err() {
                    let _ = fs::remove_file(&staging);
                }
                written?;
            }
            fs::rename(&tmp, path)
        })();
        if result.is_err() {
            let _ = fs::remove_file(&tmp);
        }
        result
    }
}
fn sibling(path: &Path, suffix: &str) -> PathBuf {
    let mut p = path.as_os_str().to_owned();
    p.push(suffix);
    p.into()
}
fn copy_tuning(target: &Settings, source: &Settings) -> Settings {
    Settings {
        center_offset: target.center_offset,
        gains: target.gains,
        ..source.clone()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn import_and_bindings() {
        let example =
            include_str!("../docs/stick-tuning-response-curves-spec-playstation-controllers.md")
                .split("```json")
                .nth(1)
                .unwrap()
                .split("```")
                .next()
                .unwrap();
        let mut p = Profile::parse(example.as_bytes()).unwrap();
        assert_eq!(p.right_stick.curve_gamma, Some(1.4));
        p.device = Some("unit".into());
        p.game = Some("fps".into());
        assert!(!p.matches(Model::DualSense, Some("other"), Some("fps")));
        assert!(p.matches(Model::DualSense, Some("unit"), Some("fps")));
        assert!(!p.matches(Model::DualSense, Some("unit"), None));
        let c = p.right_stick.center_offset;
        p.linked = true;
        p.edit(false, p.left_stick.clone()).unwrap();
        assert_eq!(c, p.right_stick.center_offset);
        assert_eq!(p.left_stick.inner_deadzone, p.right_stick.inner_deadzone);
        let mut invalid = p.left_stick.clone();
        invalid.inner_deadzone = 1.;
        let before = p.clone();
        assert!(p.edit(true, invalid).is_err());
        assert_eq!(p, before);
        assert_eq!(Profile::parse(&serde_json::to_vec(&p).unwrap()).unwrap(), p);
        assert!(Profile::parse(&vec![0; 65537]).is_err());
        p.version = 2;
        assert!(p.compile().is_err());
    }
    #[test]
    fn backup_and_interruption() -> io::Result<()> {
        let dir = std::env::temp_dir().join(format!(
            "polygon-profile-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        fs::create_dir(&dir)?;
        let path = dir.join("test.json");
        let mut p = Profile::default();
        p.save(&path)?;
        p.profile_name = "new".into();
        p.save(&path)?;
        assert_eq!(Profile::load(&sibling(&path, ".bak"))?, Profile::default());
        let tmp = sibling(&path, ".tmp");
        File::create_new(&tmp)?;
        assert!(p.save(&path).is_err());
        assert_eq!(Profile::load(&path)?, p);
        fs::remove_file(tmp)?;
        fs::write(&path, b"broken")?;
        assert!(p.save(&path).is_err());
        assert!(Profile::load(&sibling(&path, ".bak")).is_ok());
        fs::remove_file(&path)?;
        fs::remove_file(sibling(&path, ".bak"))?;
        fs::remove_dir(dir)
    }
}
