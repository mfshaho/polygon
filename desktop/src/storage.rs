use polygon_probe::{hid::Model, profile::Profile};
use serde::{Deserialize, Serialize};
use std::{
    fs::{self, File},
    io::{self, Error, Read, Write},
    path::{Path, PathBuf},
};
#[derive(Serialize, Deserialize, Clone, PartialEq)]
#[serde(default, deny_unknown_fields)]
pub struct Library {
    #[serde(skip_serializing_if = "std::collections::BTreeMap::is_empty")]
    pub output_by_port: std::collections::BTreeMap<String, polygon_probe::profile::Actions>,
    #[serde(skip_serializing_if = "std::collections::BTreeMap::is_empty")]
    pub by_port: std::collections::BTreeMap<String, String>,
    #[serde(skip_serializing_if = "std::collections::BTreeMap::is_empty")]
    pub goals: std::collections::BTreeMap<String, u32>,
    #[serde(skip_serializing)]
    pub preset_removed: bool,
    pub wz_removed: bool,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub removed_wz_models: Vec<Model>,
    pub onboarded: bool,
    pub profiles: Vec<Profile>,
    pub last: usize,
    pub restore: bool,
    pub resume_output: bool,
    pub close_tray: bool,
    pub minimize_tray: bool,
    pub start_hidden: bool,
    pub notifications: bool,
    pub fps: u32,
    pub live: bool,
    pub check: bool,
    pub high_contrast: bool,
    pub alias: String,
    pub game: String,
}
impl Default for Library {
    fn default() -> Self {
        Self {
            preset_removed: false,
            wz_removed: false,
            removed_wz_models: vec![],
            onboarded: false,
            output_by_port: Default::default(),
            by_port: Default::default(),
            goals: Default::default(),
            profiles: vec![Profile {
                profile_name: "Default".into(),
                ..Default::default()
            }],
            last: 0,
            restore: false,
            resume_output: false,
            close_tray: false,
            minimize_tray: false,
            start_hidden: false,
            notifications: false,
            fps: 30,
            live: true,
            check: true,
            high_contrast: false,
            alias: String::new(),
            game: String::new(),
        }
    }
}
pub fn directory() -> Option<PathBuf> {
    std::env::var_os("LOCALAPPDATA").map(|p| PathBuf::from(p).join("Polygon"))
}
pub const MODELS: [Model; 3] = [Model::DualSense, Model::DualShock4, Model::DualSenseEdge];
pub const WZ: &str = "WZ Pro v1";
pub fn port_model(key: &str) -> Option<Model> {
    let mut parts = key.split_once('@')?.0.split(':');
    Model::sony(
        u16::from_str_radix(parts.next()?, 16).ok()?,
        u16::from_str_radix(parts.next()?, 16).ok()?,
    )
}
pub fn is_default(p: &Profile) -> bool {
    p.profile_name.trim().eq_ignore_ascii_case("Default")
}
impl Library {
    pub fn default_index(&self, model: Model) -> Option<usize> {
        self.profiles
            .iter()
            .position(|p| p.controller_type == model && is_default(p))
    }
    pub fn protected(&self, index: usize) -> bool {
        self.profiles.get(index).is_some_and(is_default)
    }
    pub fn full(&self) -> bool {
        self.profiles
            .iter()
            .filter(|p| !is_default(p) && !p.profile_name.trim().eq_ignore_ascii_case(WZ))
            .count()
            >= 64
    }
    pub fn forget_bindings(&mut self, p: &Profile) {
        self.by_port
            .retain(|k, n| port_model(k) != Some(p.controller_type) || *n != p.profile_name);
        self.output_by_port
            .retain(|k, _| self.by_port.contains_key(k));
    }
    pub fn wz_removed_for(&self, m: Model) -> bool {
        (m == Model::DualSense && self.wz_removed) || self.removed_wz_models.contains(&m)
    }
    pub fn seed_models(&mut self) -> io::Result<()> {
        let template = self
            .profiles
            .iter()
            .find(|p| {
                p.controller_type == Model::DualSense
                    && p.profile_name.trim().eq_ignore_ascii_case(WZ)
            })
            .cloned()
            .unwrap_or(Profile::parse(include_bytes!("wz-pro.json"))?);
        for model in MODELS {
            if self.default_index(model).is_none() {
                self.profiles.push(Profile {
                    controller_type: model,
                    profile_name: "Default".into(),
                    ..Default::default()
                });
            }
            if self.wz_removed_for(model)
                || self.profiles.iter().any(|p| {
                    p.controller_type == model && p.profile_name.trim().eq_ignore_ascii_case(WZ)
                })
            {
                continue;
            }
            let mut p = template.clone();
            p.controller_type = model;
            p.profile_name = WZ.into();
            if model != Model::DualSense {
                p.actions.hz = 0;
                p.game = None;
                p.device = None;
            }
            if model == Model::DualSenseEdge {
                p.actions.hide = false;
            }
            p.compile().map_err(Error::other)?;
            self.profiles.push(p);
        }
        self.validate()
    }

    pub fn remember(&mut self, key: String, index: usize) {
        if (self.by_port.len() < 64 || self.by_port.contains_key(&key))
            && key.len() <= 512
            && let Some(p) = self.profiles.get(index)
        {
            if self.by_port.get(&key) != Some(&p.profile_name) {
                self.output_by_port.remove(&key);
            }
            self.by_port.insert(key, p.profile_name.clone());
        }
    }
    pub fn active(&self, model: Model) -> bool {
        self.profiles[self.last].matches(model, Some(self.alias.trim()), Some(self.game.trim()))
    }
    pub fn validate(&self) -> io::Result<()> {
        if self
            .output_by_port
            .keys()
            .any(|k| !self.by_port.contains_key(k))
            || self.by_port.len() > 64
            || self
                .by_port
                .iter()
                .any(|(k, n)| k.len() > 512 || n.len() > 128)
            || self.goals.len() > 64
            || self
                .goals
                .iter()
                .any(|(k, n)| k.len() > 512 || !matches!(n, 125 | 250 | 500 | 1000))
            || self.last >= self.profiles.len()
            || self.profiles.len() > 64 + MODELS.len() * 2
            || self.removed_wz_models.len() > MODELS.len()
            || ![10, 20, 30, 60].contains(&self.fps)
            || self.alias.len() > 128
            || self.game.len() > 128
        {
            return Err(Error::other("Invalid preferences or library limit"));
        }
        for (i, p) in self.profiles.iter().enumerate() {
            p.compile().map_err(Error::other)?;

            if self.profiles[..i].iter().any(|x| {
                x.controller_type == p.controller_type
                    && x.profile_name
                        .trim()
                        .eq_ignore_ascii_case(p.profile_name.trim())
            }) {
                return Err(Error::other(
                    "Choose a unique name for this controller model",
                ));
            }
        }
        Ok(())
    }
    pub fn load(dir: &Path) -> io::Result<Self> {
        let mut data = Vec::new();
        File::open(dir.join("library.json"))?
            .take(1048577)
            .read_to_end(&mut data)?;
        if data.len() > 1048576 {
            return Err(Error::other("Oversized library"));
        }
        let state: Self = serde_json::from_slice(&data)?;
        state.validate()?;
        Ok(state)
    }
    pub fn save(&self, dir: &Path) -> io::Result<()> {
        self.validate()?;
        let data = serde_json::to_vec_pretty(self)?;
        fs::create_dir_all(dir)?;
        let path = dir.join("library.json");
        let tmp = dir.join("library.tmp");
        let mut f = File::create_new(&tmp)?;
        let result = (|| {
            f.write_all(&data)?;
            f.sync_all()?;
            drop(f);
            if path.try_exists()? {
                Self::load(dir)?;
                fs::copy(&path, dir.join("library.bak"))?;
            }
            fs::rename(&tmp, path)
        })();
        if result.is_err() {
            let _ = fs::remove_file(&tmp);
        }
        result
    }
    pub fn unique(&self, model: Model, name: &str) -> String {
        let base: String = name.chars().take(29).collect();
        let mut candidate = base.clone();
        for i in 2..=72 {
            if !self.profiles.iter().any(|p| {
                p.controller_type == model
                    && p.profile_name.trim().eq_ignore_ascii_case(candidate.trim())
            }) {
                break;
            }
            candidate = format!("{base} {i}");
        }
        candidate
    }
}
