//! Signs a release. A key is one line: its private half (PKCS#8, base64), a
//! dot and its public half (x and y, hex). It is read from the environment
//! alone, and no message quotes it.
use crate::{Version, manifest, place};
use base64::{Engine, prelude::BASE64_STANDARD};
use p256::{
    ecdsa::{Signature, SigningKey, signature::Signer, signature::Verifier},
    pkcs8::DecodePrivateKey,
};
use serde_json::{Map, json};
use std::{fs, path::Path};

pub struct Key {
    private: SigningKey,
    public: String,
}

impl Key {
    pub fn read(line: &str) -> Option<Self> {
        let line: String = line.split_whitespace().collect();
        let (private, public) = line.trim_start_matches('\u{feff}').split_once('.')?;
        let der = BASE64_STANDARD.decode(private).ok()?;
        let private = SigningKey::from_pkcs8_der(&der).ok()?;
        let public = public.to_ascii_lowercase();
        // A damaged key signs nothing.
        (manifest::public_key(&public)? == *private.verifying_key())
            .then_some(Self { private, public })
    }

    pub fn public(&self) -> &str {
        &self.public
    }

    /// The manifest of a release whose files are each in a directory named
    /// after the system it is for: `windows-x64/dittoKEYS.exe`.
    pub fn manifest(&self, program: &str, version: &str, release: &Path) -> Result<String, String> {
        Version::parse(version).ok_or("a version is numbers with dots between")?;
        let mut files = Map::new();
        for entry in fs::read_dir(release).map_err(|e| e.to_string())? {
            let directory = entry.map_err(|e| e.to_string())?.path();
            if !directory.is_dir() {
                continue;
            }
            let system = directory.file_name().unwrap_or_default().to_string_lossy();
            if !["windows-x64", "linux-x64", "macos-arm64"].contains(&&*system) {
                return Err(format!("{system} is no system"));
            }
            let inside: Vec<_> = fs::read_dir(&directory)
                .map_err(|e| e.to_string())?
                .flatten()
                .map(|e| e.path())
                .collect();
            let [file] = inside.as_slice() else {
                return Err(format!("{system} needs one file"));
            };
            let name = file.file_name().unwrap_or_default().to_string_lossy();
            let size = fs::metadata(file).map_err(|e| e.to_string())?.len();
            if !manifest::plain_name(&name) || size == 0 {
                return Err(format!("{name} is empty, or GitHub would rename it"));
            }
            let sha256 = place::hash(file).map_err(|e| e.to_string())?;
            let text = manifest::signed_text(program, version, &system, &name, size, &sha256);
            let signature: Signature = self.private.sign(text.as_bytes());
            self.private
                .verifying_key()
                .verify(text.as_bytes(), &signature)
                .map_err(|e| e.to_string())?;
            files.insert(
                system.into_owned(),
                json!({"name": name, "size": size, "sha256": sha256,
                    "signature": BASE64_STANDARD.encode(signature.to_bytes())}),
            );
        }
        if files.is_empty() {
            return Err("there is nothing to sign".into());
        }
        let whole = json!({"program": program, "version": version, "files": files});
        Ok(format!("{whole:#}\n"))
    }
}
