//! The widgets that come with the app, packed from `assets/widgets/` by `build.rs`.

use au_contracts::json::Problem;

use crate::manifest::Manifest;

/// One file of a built-in widget, embedded in the program.
#[derive(Clone, Copy, Debug)]
pub struct BuiltinFile {
    pub path: &'static str,
    pub bytes: &'static [u8],
}

/// One folder of `assets/widgets/`, embedded in the program.
#[derive(Clone, Copy, Debug)]
pub struct Builtin {
    /// The folder name, which is also the widget id.
    pub id: &'static str,
    pub files: &'static [BuiltinFile],
}

impl Builtin {
    pub fn file(&self, path: &str) -> Option<&'static [u8]> {
        self.files
            .iter()
            .find(|file| file.path == path)
            .map(|file| file.bytes)
    }

    pub fn manifest(&self) -> Result<Manifest, Vec<Problem>> {
        let Some(bytes) = self.file("widget.json") else {
            return Err(vec![Problem {
                path: String::new(),
                message: format!("the built-in widget {} has no widget.json", self.id),
            }]);
        };
        let text = std::str::from_utf8(bytes).map_err(|_| {
            vec![Problem {
                path: String::new(),
                message: "widget.json is not UTF-8".to_string(),
            }]
        })?;
        Manifest::parse(text)
    }
}

/// Every folder of `assets/widgets/`, sorted by name. Adding a folder is enough.
pub fn builtin() -> &'static [Builtin] {
    BUILTINS
}

/// The built-in widget with this id, if there is one.
pub fn find(id: &str) -> Option<&'static Builtin> {
    BUILTINS.iter().find(|item| item.id == id)
}

include!(concat!(env!("OUT_DIR"), "/builtins.rs"));
