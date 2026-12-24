use crate::Backend;
use anyhow::{ensure, Context, Result};
use serde::Deserialize;
use std::{env, fs, path::PathBuf};

#[derive(Default, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Config {
    pub backend: Option<Backend>,
    #[serde(default)]
    pub sqlite: SqliteConfig,
}

#[derive(Default, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct SqliteConfig {
    pub path: Option<PathBuf>,
}

impl Config {
    pub fn load() -> Result<Self> {
        let root = env::var_os("XDG_CONFIG_HOME")
            .filter(|v| !v.is_empty())
            .map(PathBuf::from)
            .or_else(|| {
                env::var_os("HOME")
                    .filter(|v| !v.is_empty())
                    .map(|home| PathBuf::from(home).join(".config"))
            });
        let Some(root) = root else {
            return Ok(Self::default());
        };
        let dir = root.join("sq");
        let file = dir.join("config.toml");
        let contents = match fs::read_to_string(&file) {
            Ok(s) => s,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(Self::default()),
            Err(e) => return Err(e).with_context(|| format!("Reading {}", file.display())),
        };
        let mut config: Self = toml::from_str(&contents)
            .with_context(|| format!("Invalid SQ config {}", file.display()))?;
        if let Some(path) = &mut config.sqlite.path {
            ensure!(
                !path.as_os_str().is_empty(),
                "Invalid SQ config {}: sqlite.path is empty",
                file.display()
            );
            *path = dir.join(&*path);
        }
        Ok(config)
    }
}
