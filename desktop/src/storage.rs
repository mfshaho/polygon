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
    pub goals: std::collections::BTreeMap<String, u32>,
    pub preset_removed: bool,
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
impl Library {
    pub fn active(&self, model: Model) -> bool {
        self.profiles[self.last].matches(model, Some(self.alias.trim()), Some(self.game.trim()))
    }
    pub fn validate(&self) -> io::Result<()> {
        if self.goals.len() > 64
            || self
                .goals
                .iter()
                .any(|(k, n)| k.len() > 512 || !matches!(n, 125 | 250 | 500 | 1000))
            || self.last >= self.profiles.len()
            || self.profiles.len() > 64
            || ![10, 20, 30, 60].contains(&self.fps)
            || self.alias.len() > 128
            || self.game.len() > 128
        {
            return Err(Error::other("Invalid preferences or library limit"));
        }
        for (i, p) in self.profiles.iter().enumerate() {
            p.compile().map_err(Error::other)?;

            if self.profiles[..i].iter().any(|x| {
                x.profile_name
                    .trim()
                    .eq_ignore_ascii_case(p.profile_name.trim())
            }) {
                return Err(Error::other("Choose a unique name"));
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
    pub fn unique(&self, name: &str) -> String {
        let base: String = name.chars().take(29).collect();
        let mut candidate = base.clone();
        for i in 2..=66 {
            if !self
                .profiles
                .iter()
                .any(|p| p.profile_name.trim().eq_ignore_ascii_case(candidate.trim()))
            {
                break;
            }
            candidate = format!("{base} {i}");
        }
        candidate
    }
}
