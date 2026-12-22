//! Local package graph and deterministic resolution lock.
//! No package command downloads source or invokes a dependency build script.

use std::{
    collections::{BTreeMap, BTreeSet},
    fs, io,
    path::{Path, PathBuf},
};

use serde::{Deserialize, Serialize};
use syntax::lexer::{Lexer, Token};

pub const MANIFEST: &str = "real.json";
const LOCK: &str = "real.lock";
const FORMAT: u32 = 1;

type Result<T> = std::result::Result<T, String>;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Manifest {
    format: u32,
    name: String,
    version: String,
    entry: PathBuf,
    #[serde(default)]
    dependencies: Vec<Dependency>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Dependency {
    name: String,
    version: String,
    path: PathBuf,
}

struct Package {
    directory: PathBuf,
    entry: PathBuf,
    dependencies: BTreeSet<String>,
}

#[derive(Serialize)]
struct LockedPackage {
    name: String,
    version: String,
    manifest: String,
    entry: String,
    dependencies: Vec<String>,
}

#[derive(Serialize)]
struct LockFile {
    format: u32,
    root: String,
    packages: Vec<LockedPackage>,
}

pub struct Project {
    pub root_name: String,
    pub entry: PathBuf,
    packages: BTreeMap<String, Package>,
    lock_path: PathBuf,
    lock: String,
    locked: bool,
}

pub fn open(path: &Path, locked: bool) -> Result<Project> {
    let manifest = canonical(path, "project manifest")?;
    if !manifest.is_file() {
        return Err(format!(
            "Project manifest is not a file: {}",
            manifest.display()
        ));
    }
    let directory = manifest.parent().unwrap().to_path_buf();
    let mut resolver = Resolver {
        root: directory.clone(),
        current: Vec::new(),
        packages: BTreeMap::new(),
    };
    let root_name = resolver.visit(&manifest, None)?;
    let lock_path = directory.join(LOCK);
    let root_entry = resolver.packages[&root_name].0.entry.clone();
    let (packages, lock_entries): (BTreeMap<_, _>, Vec<_>) = resolver
        .packages
        .into_iter()
        .map(|(name, (package, locked))| ((name, package), locked))
        .unzip();
    let lock_contents = LockFile {
        format: FORMAT,
        root: root_name.clone(),
        packages: lock_entries,
    };
    let mut lock = serde_json::to_string_pretty(&lock_contents).map_err(|err| err.to_string())?;
    lock.push('\n');
    let project = Project {
        root_name,
        entry: root_entry,
        packages,
        lock_path,
        lock,
        locked,
    };
    let previous = project.previous_lock()?;
    if locked && previous.as_deref() != Some(project.lock.as_str()) {
        let state = if previous.is_some() {
            "does not match the package graph"
        } else {
            "is missing"
        };
        return Err(format!(
            "{} {state}; build without --locked to write it",
            project.lock_path.display()
        ));
    }
    Ok(project)
}

impl Project {
    pub fn root_dir(&self) -> &Path {
        self.lock_path.parent().unwrap()
    }

    fn previous_lock(&self) -> Result<Option<String>> {
        match fs::symlink_metadata(&self.lock_path) {
            Ok(meta) if meta.is_file() => fs::read_to_string(&self.lock_path)
                .map(Some)
                .map_err(|err| format!("Cannot read lock {}: {err}", self.lock_path.display())),
            Ok(_) => Err(format!(
                "Lock must be a regular file: {}",
                self.lock_path.display()
            )),
            Err(err) if err.kind() == io::ErrorKind::NotFound => Ok(None),
            Err(err) => Err(format!(
                "Cannot inspect lock {}: {err}",
                self.lock_path.display()
            )),
        }
    }

    pub fn write_lock(&self) -> Result<()> {
        if !self.locked && self.previous_lock()?.as_deref() != Some(self.lock.as_str()) {
            fs::write(&self.lock_path, &self.lock)
                .map_err(|err| format!("Cannot write lock {}: {err}", self.lock_path.display()))?;
        }
        Ok(())
    }

    /// A direct dependency name is a namespace. Without that prefix,
    /// module names resolve in the current package's source tree.
    pub fn resolve_import(&self, package: &str, pieces: &[&str]) -> (String, PathBuf) {
        let current = &self.packages[package];
        if let Some((first, rest)) = pieces.split_first()
            && current.dependencies.contains(*first)
        {
            let dependency = &self.packages[*first];
            if rest.is_empty() {
                return ((*first).to_owned(), dependency.entry.clone());
            }
            (
                (*first).to_owned(),
                source_file(dependency.entry.parent().unwrap(), rest),
            )
        } else {
            (
                package.to_owned(),
                source_file(current.entry.parent().unwrap(), pieces),
            )
        }
    }

    pub fn permits_source(&self, package: &str, path: &Path) -> bool {
        let current = &self.packages[package];
        path.starts_with(current.entry.parent().unwrap())
            && !self.packages.iter().any(|(name, candidate)| {
                name != package
                    && candidate.directory.starts_with(&current.directory)
                    && path.starts_with(&candidate.directory)
            })
    }
}

pub fn source_file(root: &Path, pieces: &[&str]) -> PathBuf {
    let mut file = root.to_path_buf();
    file.extend(pieces);
    file.set_extension("rl");
    file
}

fn canonical(path: &Path, kind: &str) -> Result<PathBuf> {
    path.canonicalize()
        .map_err(|err| format!("Cannot resolve {kind} {}: {err}", path.display()))
}

pub fn portable_path(path: &Path) -> String {
    path.to_string_lossy()
        .replace(std::path::MAIN_SEPARATOR, "/")
}

struct Resolver {
    root: PathBuf,
    current: Vec<PathBuf>,
    packages: BTreeMap<String, (Package, LockedPackage)>,
}

impl Resolver {
    fn relative(&self, path: &Path) -> Result<String> {
        path.strip_prefix(&self.root)
            .ok()
            .filter(|path| path.to_str().is_some())
            .map(portable_path)
            .ok_or_else(|| {
                format!(
                    "Path is not a portable project-relative path: {}",
                    path.display()
                )
            })
    }

    fn visit(&mut self, file: &Path, required: Option<&Dependency>) -> Result<String> {
        if let Some(start) = self.current.iter().position(|active| active == file) {
            let mut cycle = self.current[start..]
                .iter()
                .map(|p| self.relative(p))
                .collect::<Result<Vec<_>>>()?;
            cycle.push(self.relative(file)?);
            return Err(format!("Package dependency cycle: {}", cycle.join(" -> ")));
        }
        let input = fs::read_to_string(file)
            .map_err(|err| format!("Cannot read manifest {}: {err}", file.display()))?;
        let mut manifest: Manifest = serde_json::from_str(&input)
            .map_err(|err| format!("Invalid manifest {}: {err}", file.display()))?;
        if manifest.format != FORMAT {
            return Err(format!(
                "Unsupported manifest format {} in {}",
                manifest.format,
                file.display()
            ));
        }
        if !valid_name(&manifest.name) {
            return Err(format!(
                "Invalid Real package name {:?} in {}",
                manifest.name,
                file.display()
            ));
        }
        if !valid_version(&manifest.version) {
            return Err(format!(
                "Invalid package version {:?}; expected MAJOR.MINOR.PATCH in {}",
                manifest.version,
                file.display()
            ));
        }
        if let Some(required) = required {
            if manifest.name != required.name {
                return Err(format!(
                    "Dependency {:?} resolves to package {:?} at {}",
                    required.name,
                    manifest.name,
                    file.display()
                ));
            }
            if manifest.version != required.version {
                return Err(format!(
                    "Dependency {} requires version {}, found {} at {}",
                    required.name,
                    required.version,
                    manifest.version,
                    file.display()
                ));
            }
        }
        let relative_manifest = self.relative(file)?;
        if let Some((_, previous)) = self.packages.get(&manifest.name) {
            if previous.manifest != relative_manifest || previous.version != manifest.version {
                return Err(format!(
                    "Conflicting sources for package {}: {} and {}",
                    manifest.name, previous.manifest, relative_manifest
                ));
            }
            return Ok(manifest.name);
        }
        let directory = file.parent().unwrap().to_path_buf();
        if manifest.entry.is_absolute() || manifest.entry.extension().is_none_or(|ext| ext != "rl")
        {
            return Err(format!(
                "Package {} entry must be a relative .rl file",
                manifest.name
            ));
        }
        let entry = canonical(&directory.join(&manifest.entry), "package entry")?;
        if !entry.is_file() || !entry.starts_with(&directory) {
            return Err(format!(
                "Package {} entry must be a file inside its package",
                manifest.name
            ));
        }
        manifest.dependencies.sort_by(|a, b| a.name.cmp(&b.name));
        self.current.push(file.to_path_buf());
        let mut names = BTreeSet::new();
        for dependency in &manifest.dependencies {
            if !valid_name(&dependency.name) || !valid_version(&dependency.version) {
                return Err(format!(
                    "Invalid dependency name or exact version in {}: {}@{}",
                    manifest.name, dependency.name, dependency.version
                ));
            }
            if !names.insert(dependency.name.clone()) {
                return Err(format!(
                    "Duplicate dependency {} in {}",
                    dependency.name, manifest.name
                ));
            }
            if dependency.path.is_absolute() || dependency.path.as_os_str().is_empty() {
                return Err(format!(
                    "Dependency {} path must be a relative project directory",
                    dependency.name
                ));
            }
            let source = canonical(&directory.join(&dependency.path), "dependency directory")?;
            if !source.is_dir() || !source.starts_with(&self.root) {
                return Err(format!(
                    "Dependency {} path must be a directory inside the project root",
                    dependency.name
                ));
            }
            let manifest_file = source.join(MANIFEST);
            let file = canonical(&manifest_file, "dependency manifest")?;
            if file != manifest_file || !file.is_file() {
                return Err(format!(
                    "Dependency {} manifest must be a regular {MANIFEST} file inside its package",
                    dependency.name
                ));
            }
            self.visit(&file, Some(dependency))?;
        }
        self.current.pop();
        if self.packages.contains_key(&manifest.name) {
            return Err(format!("Conflicting sources for package {}", manifest.name));
        }
        let locked = LockedPackage {
            name: manifest.name.clone(),
            version: manifest.version,
            manifest: relative_manifest,
            entry: self.relative(&entry)?,
            dependencies: names.iter().cloned().collect(),
        };
        self.packages.insert(
            manifest.name.clone(),
            (
                Package {
                    directory,
                    entry,
                    dependencies: names,
                },
                locked,
            ),
        );
        Ok(manifest.name)
    }
}

fn valid_name(name: &str) -> bool {
    let mut lexer = Lexer::new(name);
    matches!(lexer.next(), Some(Ok((0, Token::Ident(_), end))) if end == name.len())
        && lexer.next().is_none()
        && !syntax::is_private_builtin(name)
}

fn valid_version(version: &str) -> bool {
    let mut parts = version.split('.');
    let numbers = (0..3).all(|_| {
        parts.next().is_some_and(|p| {
            !p.is_empty()
                && (p == "0" || !p.starts_with('0'))
                && p.bytes().all(|byte| byte.is_ascii_digit())
                && p.parse::<u64>().is_ok()
        })
    });
    numbers && parts.next().is_none()
}
