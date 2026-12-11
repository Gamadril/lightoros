use std::collections::HashMap;
use std::fmt::{Display, Formatter};
use std::ops::{Deref, DerefMut};
use std::path::Path;
use std::sync::Arc;

use libloading::Library;
use lightoros_plugin_base::input::{CreateInputPluginResult, PluginInputTrait};
use lightoros_plugin_base::output::{CreateOutputPluginResult, PluginOutputTrait};
use lightoros_plugin_base::transform::{CreateTransformPluginResult, PluginTransformTrait};
use lightoros_plugin_base::*;

/// A plugin object bundled with the library its code lives in.
/// Field order matters: `obj` is dropped before the library can be unloaded.
pub(crate) struct Plugin<T: ?Sized> {
    obj: Box<T>,
    _lib: Arc<Library>,
}

impl<T: ?Sized> Deref for Plugin<T> {
    type Target = T;
    fn deref(&self) -> &T {
        &self.obj
    }
}

impl<T: ?Sized> DerefMut for Plugin<T> {
    fn deref_mut(&mut self) -> &mut T {
        &mut self.obj
    }
}

impl<T: ?Sized + Display> Display for Plugin<T> {
    fn fmt(&self, f: &mut Formatter) -> std::fmt::Result {
        self.obj.fmt(f)
    }
}

/// Plugins found in the plugin folder, by name.
pub(crate) struct Registry {
    plugins: HashMap<String, (PluginKind, Arc<Library>)>,
}

impl Registry {
    /// Loads every lightoros plugin library in `folder` once.
    /// Files that are no valid plugins or were built for another API version are skipped with a message.
    pub fn scan(folder: &str) -> PluginResult<Registry> {
        let entries = match std::fs::read_dir(folder) {
            Ok(entries) => entries,
            Err(err) => return plugin_err!("Cannot read plugin folder '{}': {}", folder, err),
        };

        let mut plugins = HashMap::new();
        for entry in entries.flatten() {
            let path = entry.path();
            if !is_plugin_file(&path) {
                continue;
            }
            match load(&path) {
                Ok((info_name, kind, lib)) => {
                    plugins.insert(info_name, (kind, Arc::new(lib)));
                }
                Err(err) => eprintln!("Skipping plugin '{}': {}", path.display(), err),
            }
        }
        Ok(Registry { plugins })
    }

    fn library(&self, name: &str, kind: PluginKind) -> PluginResult<&Arc<Library>> {
        match self.plugins.get(name) {
            Some((found, lib)) if *found == kind => Ok(lib),
            Some((found, _)) => {
                plugin_err!("Plugin '{}' is {:?}, expected {:?}", name, found, kind)
            }
            None => plugin_err!("Plugin '{}' not found", name),
        }
    }

    pub fn create_input(
        &self,
        name: &str,
        config: &serde_json::Value,
    ) -> PluginResult<Plugin<dyn PluginInputTrait>> {
        let lib = self.library(name, PluginKind::Input)?;
        // Safety: signature defined by export_plugin!, API version checked in load()
        let create =
            unsafe { lib.get::<fn(&serde_json::Value) -> CreateInputPluginResult>(b"create") };
        match create {
            Ok(create) => Ok(Plugin {
                obj: create(config)?,
                _lib: lib.clone(),
            }),
            Err(err) => plugin_err!("Plugin '{}' has no create function: {}", name, err),
        }
    }

    pub fn create_output(
        &self,
        name: &str,
        config: &serde_json::Value,
    ) -> PluginResult<Plugin<dyn PluginOutputTrait>> {
        let lib = self.library(name, PluginKind::Output)?;
        // Safety: signature defined by export_plugin!, API version checked in load()
        let create =
            unsafe { lib.get::<fn(&serde_json::Value) -> CreateOutputPluginResult>(b"create") };
        match create {
            Ok(create) => Ok(Plugin {
                obj: create(config)?,
                _lib: lib.clone(),
            }),
            Err(err) => plugin_err!("Plugin '{}' has no create function: {}", name, err),
        }
    }

    pub fn create_transform(
        &self,
        name: &str,
        config: &serde_json::Value,
    ) -> PluginResult<Plugin<dyn PluginTransformTrait>> {
        let lib = self.library(name, PluginKind::Transform)?;
        // Safety: signature defined by export_plugin!, API version checked in load()
        let create =
            unsafe { lib.get::<fn(&serde_json::Value) -> CreateTransformPluginResult>(b"create") };
        match create {
            Ok(create) => Ok(Plugin {
                obj: create(config)?,
                _lib: lib.clone(),
            }),
            Err(err) => plugin_err!("Plugin '{}' has no create function: {}", name, err),
        }
    }
}

fn is_plugin_file(path: &Path) -> bool {
    let Some(file_name) = path.file_name().and_then(|n| n.to_str()) else {
        return false;
    };
    let is_dylib =
        path.extension().and_then(|e| e.to_str()) == Some(std::env::consts::DLL_EXTENSION);
    is_dylib
        && (file_name.contains("lightoros_input")
            || file_name.contains("lightoros_output")
            || file_name.contains("lightoros_transform"))
}

fn load(path: &Path) -> PluginResult<(String, PluginKind, Library)> {
    // Safety: loading runs the library's initializers; only lightoros plugin files get here
    let lib = match unsafe { Library::new(path) } {
        Ok(lib) => lib,
        Err(err) => return plugin_err!("{}", err),
    };

    // read the version before calling any function, other versions may have other signatures
    // Safety: the symbol is a plain u32 static exported by export_plugin!
    let version = match unsafe { lib.get::<*const u32>(b"LIGHTOROS_API_VERSION") } {
        Ok(version) => unsafe { **version },
        Err(_) => return plugin_err!("no API version (too old or not built for this platform)"),
    };
    if version != API_VERSION {
        return plugin_err!(
            "API version {} does not match engine API version {}",
            version,
            API_VERSION
        );
    }

    // Safety: signature defined by export_plugin! for this API version
    let info = match unsafe { lib.get::<fn() -> PluginInfo>(b"info") } {
        Ok(info) => info(),
        Err(err) => return plugin_err!("no info function: {}", err),
    };
    Ok((info.name.to_string(), info.kind, lib))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn skips_invalid_plugin_files() {
        let dir = std::env::temp_dir().join(format!("lightoros_registry_{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let file = format!(
            "liblightoros_input_broken.{}",
            std::env::consts::DLL_EXTENSION
        );
        std::fs::write(dir.join(file), b"not a library").unwrap();

        let registry = Registry::scan(dir.to_str().unwrap()).unwrap();
        assert!(registry.plugins.is_empty());
        assert!(
            registry
                .create_input("broken", &serde_json::Value::Null)
                .is_err()
        );
        assert!(Registry::scan("/nonexistent/lightoros").is_err());

        std::fs::remove_dir_all(&dir).unwrap();
    }
}
