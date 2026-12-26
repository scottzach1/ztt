//! The models that `ztt model get` can download.

/// They are at one revision each, so the file behind an address never changes.
#[derive(Clone, Copy, Debug)]
pub struct Entry {
    pub name: &'static str,
    pub languages: &'static str,
    pub licence: &'static str,
    /// In bytes.
    pub size: u64,
    pub sha256: &'static str,
    revision: &'static str,
}

impl Entry {
    pub fn url(&self) -> String {
        let Self { name, revision, .. } = self;
        format!(
            "https://huggingface.co/handy-computer/{name}-gguf/resolve/{revision}/{name}-Q8_0.gguf"
        )
    }
}

/// The default is the first.
pub const CATALOG: [Entry; 4] = [
    Entry {
        name: "parakeet-unified-en-0.6b",
        languages: "English",
        licence: "NVIDIA Open Model License",
        size: 731_357_568,
        sha256: "4b50b6dd862bf6e346929aaf4f5eaacec003bfa3f56462d6c874b41ef2f38795",
        revision: "843b1b175ace04f5a89d379c79e2518c0d065b25",
    },
    Entry {
        name: "parakeet-ultra",
        languages: "25 languages",
        licence: "CC BY 4.0",
        size: 740_363_168,
        sha256: "007a59761e9258779f189df396b50d12b83bb5b79e66df4b955c230d2f2a0a59",
        revision: "a1539be1b849ea7463b88343e5277b373d0c4ea9",
    },
    Entry {
        name: "cohere-transcribe-2.0-nano",
        languages: "14 languages",
        licence: "Apache 2.0",
        size: 527_797_280,
        sha256: "2afb16bce03e75f2c25aefc3dbc0eaba8734a98a6ddb3bba50147d6b6fcbcd89",
        revision: "e964315c3683c5c767418452ccce0819f455ac11",
    },
    Entry {
        name: "whisper-large-v3-turbo",
        languages: "99 languages",
        licence: "MIT",
        size: 886_381_728,
        sha256: "257aa7ec9121c22c167d5e2c49e3e76b4ba0e6e27ebc13074eba0a80f8190220",
        revision: "18ada752005f5fddef499256f9a458d0b37a203a",
    },
];

pub fn find(name: &str) -> Option<&'static Entry> {
    CATALOG.iter().find(|entry| entry.name == name)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::{DEFAULT_MODEL, check_model_name};

    #[test]
    fn every_entry_is_pinned() {
        assert_eq!(CATALOG[0].name, DEFAULT_MODEL);
        let is_hex = |text: &str, length| {
            text.len() == length && text.bytes().all(|it| b"0123456789abcdef".contains(&it))
        };
        for entry in CATALOG {
            assert_eq!(check_model_name(entry.name), Ok(()));
            assert!(is_hex(entry.sha256, 64) && is_hex(entry.revision, 40));
            assert!(entry.size > 0);
        }
    }
}
