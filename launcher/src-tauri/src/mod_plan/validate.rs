use super::*;
use std::collections::BTreeMap;

// Serde also accepts positional arrays for named structs. Schema 1 has no nested
// lists, and only the root, package and feature output objects are outside lists.
// Parse typed fields first so duplicate keys cannot be hidden by Value.
pub(super) fn object_fields(text: &str) -> Result<()> {
    use serde_json::Value;
    fn named(v: &Value) -> bool {
        match v {
            Value::Array(items) => items.iter().all(|item| !item.is_array() && named(item)),
            Value::Object(fields) => {
                fields.values().all(named)
                    && (!fields.contains_key("prepare") || v["install"].is_object())
            }
            _ => true,
        }
    }
    let root: Value = serde_json::from_str(text)?;
    ensure!(
        root.is_object() && root["package"].is_object() && named(&root),
        "Manifest records must be JSON objects with named fields"
    );
    Ok(())
}

fn id(value: &str) -> Result<()> {
    ensure!(
        (1..=64).contains(&value.len())
            && value.as_bytes()[0].is_ascii_lowercase()
            && value
                .bytes()
                .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-'),
        "Invalid manifest ID"
    );
    Ok(())
}

fn label(name: &str) -> Result<()> {
    ensure!(
        !name.trim().is_empty() && name.len() <= 128 && !name.chars().any(char::is_control),
        "Invalid display name"
    );
    Ok(())
}

pub(super) fn digest(hash: &str) -> Result<()> {
    ensure!(
        hash.len() == 64
            && hash
                .bytes()
                .all(|b| b.is_ascii_hexdigit() && !b.is_ascii_uppercase()),
        "Expected a lowercase SHA-256 digest"
    );
    Ok(())
}

fn file(path: &str) -> Result<()> {
    ensure!(
        path.len() <= 240
            && path.split('/').all(|part| {
                crate::safe_name(part)
                    && !part.starts_with(['.', ' '])
                    && part
                        .bytes()
                        .all(|b| b.is_ascii_alphanumeric() || b"._- +".contains(&b))
            }),
        "Expected a portable relative file path"
    );
    Ok(())
}

fn directory(path: &str) -> Result<()> {
    file(path.strip_suffix('/').context("Directory must end in /")?)
}

// Claim both files and whole generated subtrees. Check ancestors in both directions,
// even on a case-sensitive host, because the guest also sees these names.
#[derive(Default)]
struct Claims(BTreeSet<String>);

impl Claims {
    fn add(&mut self, path: &str) -> Result<()> {
        let key = path.trim_end_matches('/').to_ascii_lowercase();
        let prefix = format!("{key}/");
        ensure!(
            !key.match_indices('/')
                .any(|(i, _)| self.0.contains(&key[..i]))
                && !self
                    .0
                    .range(prefix.clone()..)
                    .next()
                    .is_some_and(|p| p.starts_with(&prefix))
                && self.0.insert(key),
            "Conflicting manifest paths at {path}"
        );
        Ok(())
    }
}

fn download(input: &Input) -> Result<()> {
    id(&input.id)?;
    label(&input.version)?;
    digest(&input.sha256)?;
    ensure!(input.bytes > 0, "Empty dependency");
    let raw = &input.url;
    let url = reqwest::Url::parse(raw).context("Invalid dependency URL")?;
    // Syntax only. A future downloader must enforce its own origin and redirect policy.
    ensure!(
        raw.len() <= 2048
            && raw == url.as_str()
            && url.scheme() == "https"
            && url.domain().is_some_and(|d| {
                d.len() <= 253
                    && d.contains('.')
                    && !d.ends_with(".localhost")
                    && d.split('.').all(|part| {
                        (1..=63).contains(&part.len())
                            && !part.starts_with('-')
                            && !part.ends_with('-')
                            && part.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-')
                    })
            })
            && url.port().is_none()
            && url.username().is_empty()
            && url.password().is_none()
            && url.fragment().is_none()
            && url.path() != "/",
        "Expected a canonical HTTPS dependency URL"
    );
    Ok(())
}

fn outputs(f: &Feature, destinations: &mut Claims) -> Result<()> {
    let out = &f.install;
    directory(&out.to)?;
    ensure!(
        out.to.starts_with("mods/") && out.to != "mods/",
        "Generated data needs a mods subfolder"
    );
    ensure!(
        !out.files.is_empty() || !out.directories.is_empty(),
        "Missing generated outputs"
    );
    for path in &out.files {
        file(path)?;
    }
    for path in &out.directories {
        directory(path)?;
    }
    for path in out.files.iter().chain(&out.directories) {
        let destination = format!("{}{path}", out.to);
        ensure!(destination.len() <= 240, "Output path too long");
        destinations.add(&destination)?;
    }
    let mut checks = Claims::default();
    let required = out
        .required
        .iter()
        .chain(f.inputs.iter().flat_map(|d| &d.required_outputs));
    for path in required.clone() {
        file(path)?;
    }
    for path in &out.cache {
        directory(path)?;
    }
    for path in required.chain(&out.cache) {
        ensure!(
            out.to.len() + path.len() <= 240
                && out
                    .directories
                    .iter()
                    .any(|d| path.starts_with(d) && path.len() > d.len()),
            "Checked files and caches must lie inside a generated directory"
        );
        checks.add(path)?;
    }
    Ok(())
}

#[derive(Default)]
struct Tools {
    paths: Claims,
    pins: BTreeMap<String, String>,
}

impl Tools {
    fn add(&mut self, platform: &str, path: &str, pin: &str) -> Result<()> {
        file(path)?;
        digest(pin)?;
        ensure!(
            path.starts_with("tools/")
                && match platform {
                    "windows-x86_64" => path.ends_with(".exe"),
                    "linux-x86_64" => !path.rsplit('/').next().unwrap().contains('.'),
                    _ => false,
                },
            "Expected a package tool for a supported platform"
        );
        // Multiple features can share an identical tool. Reject case aliases
        // and file/directory conflicts between any two package members.
        if let Some(prior) = self.pins.get(path) {
            ensure!(prior == pin, "Conflicting tool checksums");
        } else {
            self.paths.add(path)?;
            self.pins.insert(path.to_owned(), pin.to_owned());
        }
        Ok(())
    }
}

fn steps(f: &Feature, tools: &mut Tools) -> Result<()> {
    let mut used = BTreeSet::new();
    let mut copies = BTreeSet::new();
    ensure!(!f.prepare.is_empty(), "Missing preparation steps");
    for (i, step) in f.prepare.iter().enumerate() {
        match step {
            Step::InteriorCatalog {
                path,
                sha256,
                linux_path,
                linux_sha256,
            } => {
                ensure!(
                    f.prepare.len() == 1
                        && !f.optional
                        && path == "tools/vickimod-catalog.exe"
                        && linux_path == "tools/vickimod-catalog"
                        && f.install.to == "mods/vickimod/catalog/generated/"
                        && f.install.files == ["interiors_catalog.json"]
                        && f.install.directories.is_empty()
                        && f.inputs.is_empty(),
                    "Invalid interior catalog recipe"
                );
                tools.add("windows-x86_64", path, sha256)?;
                tools.add("linux-x86_64", linux_path, linux_sha256)?;
            }
            Step::PackageTool {
                platform,
                path,
                sha256,
                linux_path,
                linux_sha256,
                args,
            } => {
                ensure!(i == 0, "Package tool must be the first step");
                tools.add(platform, path, sha256)?;
                match (linux_path, linux_sha256) {
                    (None, None) => {}
                    (Some(path), Some(pin)) if platform == "windows-x86_64" => {
                        tools.add("linux-x86_64", path, pin)?;
                    }
                    _ => anyhow::bail!(
                        "Expected linuxPath and linuxSha256 together on a Windows tool"
                    ),
                }
                let mut output_count = 0;
                ensure!(args.len() <= 64, "Too many tool arguments");
                for arg in args {
                    match arg {
                        Argument::Literal { literal } => {
                            id(literal
                                .strip_prefix("--")
                                .context("Only long option flags are allowed")?)?;
                        }
                        Argument::Path {
                            path: ContextPath::NewOutputDir,
                        } => output_count += 1,
                        Argument::Path {
                            path: ContextPath::GameDir,
                        } => {}
                        Argument::Input {
                            input,
                            omit_if_absent,
                        } => {
                            let source = f
                                .inputs
                                .iter()
                                .find(|d| d.id == *input)
                                .context("Unknown tool input")?;
                            ensure!(
                                source.optional == *omit_if_absent,
                                "Input optionality mismatch"
                            );
                            used.insert(input);
                        }
                    }
                }
                ensure!(
                    output_count == 1,
                    "Tool needs exactly one new output directory"
                );
            }
            Step::CopyZipMember { input, member, to } => {
                file(member)?;
                file(to)?;
                ensure!(
                    f.inputs.iter().any(|d| d.id == *input && !d.optional),
                    "Copy needs a required input"
                );
                ensure!(
                    f.install.files.contains(to) && copies.insert(to),
                    "Invalid or duplicate copy target"
                );
                used.insert(input);
            }
        }
    }
    ensure!(used.len() == f.inputs.len(), "Unused feature input");
    if matches!(f.prepare.first(), Some(Step::CopyZipMember { .. })) {
        ensure!(
            f.install.directories.is_empty() && copies.len() == f.install.files.len(),
            "Every output of a copy-only feature must have a copy step"
        );
    }
    Ok(())
}

pub(super) fn manifest(m: &mut Manifest) -> Result<()> {
    ensure!(m.schema == 1, "Unsupported mod manifest schema");
    id(&m.id)?;
    semver::Version::parse(&m.version).context("Invalid mod version")?;
    ensure!(
        m.game_build.split('.').count() == 4
            && m.game_build
                .split('.')
                .all(|n| n.parse::<u16>().is_ok_and(|v| v.to_string() == n)),
        "Expected a four-part game build"
    );
    file(&m.package.file)?;
    ensure!(
        !m.package.file.contains('/') && m.package.file.ends_with(".zip"),
        "Expected a ZIP filename"
    );
    digest(&m.package.sha256)?;
    ensure!(
        (1..=64).contains(&m.components.len()),
        "Expected 1 to 64 components"
    );

    let mut destinations = Claims::default();
    let mut tools = Tools::default();
    let mut urls = BTreeMap::new();
    let mut sizes = BTreeMap::new();
    let mut ids = BTreeSet::new();
    // Bound every possible subset sum to what's exactly representable over IPC.
    let mut remaining = (1_u64 << 53) - 1;
    for c in &m.components {
        id(&c.id)?;
        label(&c.name)?;
        ensure!(ids.insert(&c.id), "Duplicate component {}", c.id);
        ensure!(!c.install.is_empty(), "Missing install files for {}", c.id);
        for mapping in &c.install {
            file(&mapping.from)?;
            file(&mapping.to)?;
            ensure!(mapping.to.starts_with("mods/"), "Destination outside mods/");
            destinations.add(&mapping.to)?;
        }
        let mut features = BTreeSet::new();
        for f in &c.features {
            id(&f.id)?;
            label(&f.name)?;
            ensure!(features.insert(&f.id), "Duplicate feature {}", f.id);
            semver::Version::parse(&f.data_version).context("Invalid data version")?;
            ensure!(
                f.data_format > 0 && f.estimated_output_bytes > 0,
                "Invalid feature metadata"
            );
            remaining = remaining
                .checked_sub(f.estimated_output_bytes)
                .context("Output size exceeds limit")?;
            let mut inputs = BTreeSet::new();
            for d in &f.inputs {
                download(d)?;
                ensure!(inputs.insert(&d.id), "Duplicate input {}", d.id);
                ensure!(
                    urls.insert(&d.url, &d.sha256)
                        .is_none_or(|h| h == &d.sha256),
                    "Conflicting URL checksums"
                );
                ensure!(
                    sizes
                        .insert(&d.sha256, d.bytes)
                        .is_none_or(|s| s == d.bytes),
                    "Conflicting input sizes"
                );
                remaining = remaining
                    .checked_sub(d.bytes)
                    .context("Download size exceeds limit")?;
            }
            outputs(f, &mut destinations)?;
            steps(f, &mut tools)?;
        }
    }
    for c in &m.components {
        let mut seen = BTreeSet::new();
        for dep in &c.requires {
            ensure!(
                ids.contains(dep),
                "Unknown component dependency in {}",
                c.id
            );
            ensure!(seen.insert(dep), "Duplicate dependency in {}", c.id);
        }
    }

    // Stable topological order. At most 64 components, including unselected ones.
    let mut pending = std::mem::take(&mut m.components);
    let mut ready = BTreeSet::new();
    while !pending.is_empty() {
        let next = pending
            .iter()
            .position(|c| c.requires.iter().all(|id| ready.contains(id)))
            .context("Component dependency cycle")?;
        let component = pending.remove(next);
        ready.insert(component.id.clone());
        m.components.push(component);
    }
    Ok(())
}
