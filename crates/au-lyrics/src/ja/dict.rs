//! Where the Japanese dictionary comes from.

use std::path::PathBuf;
use std::sync::Arc;

use au_contracts::error::{CoreError, ErrorCode};
use lindera::dictionary::Dictionary;

/// The files of a built Lindera dictionary, in memory.
#[derive(Clone, Debug)]
pub struct DictionaryFiles {
    pub metadata: Vec<u8>,
    pub char_def: Vec<u8>,
    pub unk: Vec<u8>,
    pub trie: Vec<u8>,
    pub vals_idx: Vec<u8>,
    pub vals: Vec<u8>,
    pub words_idx: Vec<u8>,
    pub words: Vec<u8>,
    pub matrix: Vec<u8>,
}

/// Where `Japanese::load` takes its dictionary from.
#[derive(Clone, Debug)]
pub enum DictSource {
    /// The dictionary compiled into the binary with the `ja-embedded` feature.
    Embedded,
    /// A directory holding Lindera's built IPADIC or SudachiDict files.
    Directory(PathBuf),
    /// The built dictionary files in memory, for platforms without a filesystem.
    Files(Box<DictionaryFiles>),
}

pub(crate) fn load_dictionary(source: DictSource) -> Result<Dictionary, CoreError> {
    let loaded = match source {
        DictSource::Embedded => {
            #[cfg(not(feature = "ja-embedded"))]
            {
                return Err(CoreError::new(
                    ErrorCode::Unsupported,
                    "the Japanese dictionary is not embedded in this build",
                ));
            }
            #[cfg(feature = "ja-embedded")]
            {
                lindera::dictionary::load_dictionary("embedded://ipadic")
            }
        }
        DictSource::Directory(path) => lindera::dictionary::load_fs_dictionary(&path),
        DictSource::Files(files) => load_files(*files),
    };
    loaded.map_err(|err| CoreError::new(ErrorCode::Corrupt, format!("Japanese dictionary: {err}")))
}

fn load_files(files: DictionaryFiles) -> lindera::LinderaResult<Dictionary> {
    let metadata = lindera::dictionary::Metadata::load(&files.metadata)?;
    metadata.validate_format_version()?;
    let prefix_dictionary = lindera::dictionary::core::prefix_dictionary::PrefixDictionary::load(
        files.trie,
        files.vals_idx,
        files.vals,
        files.words_idx,
        files.words,
    )?;
    let connection_cost_matrix =
        lindera::dictionary::core::connection_cost_matrix::ConnectionCostMatrix::load(files.matrix)?;
    let character_definition =
        lindera::dictionary::core::character_definition::CharacterDefinition::load(&files.char_def)?;
    let unknown_dictionary = lindera::dictionary::core::unknown_dictionary::UnknownDictionary::load(&files.unk)?;
    Ok(Dictionary {
        prefix_dictionary: Arc::new(prefix_dictionary),
        connection_cost_matrix: Arc::new(connection_cost_matrix),
        character_definition: Arc::new(character_definition),
        unknown_dictionary: Arc::new(unknown_dictionary),
        metadata: Arc::new(metadata),
    })
}
