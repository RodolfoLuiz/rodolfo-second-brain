#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Digest {
    Sha256(String),
    // The hub publishes no SHA-256 for the files it keeps in Git itself, only their blob id.
    GitBlob(String),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ModelFile {
    pub path: String,
    pub size: u64,
    pub digest: Digest,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ModelSpec {
    pub name: String,
    pub dimensions: usize,
    pub repository: String,
    pub revision: String,
    pub license: String,
    pub max_tokens: usize,
    // The graph first, then the files it keeps outside itself, then the tokenizer files.
    pub graph: ModelFile,
    pub weights: Vec<ModelFile>,
    pub tokenizer: ModelFile,
    pub config: ModelFile,
    pub special_tokens: ModelFile,
    pub tokenizer_config: ModelFile,
}

impl ModelSpec {
    pub fn files(&self) -> impl Iterator<Item = &ModelFile> {
        [&self.graph].into_iter().chain(&self.weights).chain([
            &self.tokenizer,
            &self.config,
            &self.special_tokens,
            &self.tokenizer_config,
        ])
    }

    pub fn size(&self) -> u64 {
        self.files().map(|file| file.size).sum()
    }
}

fn file(path: &str, size: u64, digest: Digest) -> ModelFile {
    ModelFile {
        path: path.to_owned(),
        size,
        digest,
    }
}

fn sha256(hex: &str) -> Digest {
    Digest::Sha256(hex.to_owned())
}

fn git(hex: &str) -> Digest {
    Digest::GitBlob(hex.to_owned())
}

// Sizes and digests as the public metadata of the hub gave them for this revision.
pub fn bge_m3() -> ModelSpec {
    ModelSpec {
        name: "bge-m3@5617a9f".to_owned(),
        dimensions: 1024,
        repository: "BAAI/bge-m3".to_owned(),
        revision: "5617a9f61b028005a4858fdac845db406aefb181".to_owned(),
        license: "MIT".to_owned(),
        max_tokens: 1024,
        graph: file(
            "onnx/model.onnx",
            724_923,
            sha256("f84251230831afb359ab26d9fd37d5936d4d9bb5d1d5410e66442f630f24435b"),
        ),
        weights: vec![
            file(
                "onnx/model.onnx_data",
                2_266_820_608,
                sha256("1eebfb28493f67bba03ce0ef64bfdc7fc5a3bd9d7493f818bb1d78cd798416b4"),
            ),
            file(
                "onnx/Constant_7_attr__value",
                65_552,
                git("3cdc05e5f550d8bd136f28efcea0ad5e6b4169c8"),
            ),
        ],
        tokenizer: file(
            "tokenizer.json",
            17_098_108,
            sha256("21106b6d7dab2952c1d496fb21d5dc9db75c28ed361a05f5020bbba27810dd08"),
        ),
        config: file("config.json", 687, git("e6eda1c72da8f9dc30fdd9b69c73d35af3b7a7ad")),
        special_tokens: file(
            "special_tokens_map.json",
            964,
            git("b1879d702821e753ffe4245048eee415d54a9385"),
        ),
        tokenizer_config: file(
            "tokenizer_config.json",
            444,
            git("dc69ac559dcba2694012009aaa108c614541789a"),
        ),
    }
}
