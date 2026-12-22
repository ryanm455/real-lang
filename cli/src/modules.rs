use std::{
    borrow::Cow,
    collections::{HashMap, hash_map::Entry},
    fs,
    path::{Path, PathBuf},
};

use ariadne::Label;
use errors::{Diagnostic, FileId, SimpleSpan, error_report};
use symbols::interner::Symbol;
use syntax::{
    SourceOrigin,
    ast::{Import, SourceUnit, Stmt, StmtKind},
    modules::{Names, declaration, resolve_names},
    parse_unit,
    type_provider::TypeStorage,
};

use crate::{
    Diagnostics, ReportTy, SourceMap,
    api_docs::ApiDocs,
    packages::{self, Project},
};

enum ImportError {
    Diagnostic(Diagnostic),
    Import(SimpleSpan, String),
}

impl ImportError {
    fn into_report(self) -> ReportTy {
        match self {
            Self::Diagnostic(err) => err.to_report(),
            Self::Import(span, message) => {
                let builder = error_report(span).with_message(&message);
                let builder = if span.start == span.end {
                    builder
                } else {
                    builder.with_label(Label::new(span).with_message(message))
                };
                builder.finish()
            }
        }
    }
}

type Exports = HashMap<Symbol, (Symbol, bool)>;

struct ModuleFile {
    module: String,
    path: PathBuf,
    package: Option<String>,
}

pub(super) struct ParsedProgram {
    pub statements: Vec<Stmt>,
    pub types: TypeStorage,
    pub sources: SourceMap,
    pub documentation: Option<ApiDocs>,
}

pub(super) fn load(
    path: &Path,
    file: FileId,
    types: TypeStorage,
    sources: SourceMap,
    verbose: bool,
    project: Option<&Project>,
    document: bool,
) -> Result<ParsedProgram, Diagnostics> {
    let mut loader = Loader {
        root: PathBuf::new(),
        types,
        sources,
        verbose,
        stack: Vec::new(),
        loaded: HashMap::new(),
        statements: Vec::new(),
        project,
        documentation: document.then(ApiDocs::default),
    };
    if let Err(report) = loader.entry(path, file) {
        return Err((vec![report.into_report()], loader.sources));
    }
    Ok(ParsedProgram {
        statements: loader.statements,
        types: loader.types,
        sources: loader.sources,
        documentation: loader.documentation,
    })
}

struct Loader<'project> {
    root: PathBuf,
    project: Option<&'project Project>,
    documentation: Option<ApiDocs>,
    types: TypeStorage,
    sources: SourceMap,
    verbose: bool,
    stack: Vec<PathBuf>,
    loaded: HashMap<PathBuf, Exports>,
    statements: Vec<Stmt>,
}

fn report(span: SimpleSpan, message: impl Into<String>) -> ImportError {
    ImportError::Import(span, message.into())
}

impl Loader<'_> {
    fn document(&mut self, module: Option<&str>, package: Option<&str>, unit: &SourceUnit) {
        if let Some(docs) = &mut self.documentation
            && self
                .project
                .is_none_or(|project| package == Some(project.root_name.as_str()))
        {
            docs.record(module, &unit.statements, &self.types);
        }
    }

    fn read_file(
        &mut self,
        path: &Path,
        file: FileId,
        origin: SimpleSpan,
    ) -> Result<SourceUnit, ImportError> {
        let display = file.as_str();
        let source = fs::read_to_string(path).map_err(|err| {
            self.sources.entry(display).or_insert(Cow::Borrowed(""));
            report(origin, format!("Cannot read {display}: {err}"))
        })?;
        if self.verbose {
            println!("Parsing {display}");
        }
        self.sources.insert(display, Cow::Owned(source.clone()));
        let types = std::mem::take(&mut self.types);
        let (unit, types) = parse_unit(display, &source, types, SourceOrigin::User)
            .map_err(ImportError::Diagnostic)?;
        self.types = types;
        Ok(unit)
    }

    fn entry(&mut self, path: &Path, file: FileId) -> Result<(), ImportError> {
        let span = SimpleSpan::dummy(file);
        let mut unit = self.read_file(path, file, span)?;
        let package = self.project.map(|project| project.root_name.as_str());
        self.document(None, package, &unit);
        if !unit.imports.is_empty() {
            let canonical = path
                .canonicalize()
                .map_err(|err| report(span, format!("Cannot resolve {}: {err}", file.as_str())))?;
            // The project root is the real entry file's containing directory,
            // not the working directory or each importing file's directory.
            self.root = canonical.parent().unwrap().to_path_buf();
            self.stack.push(canonical);
            let declared: Names = unit
                .statements
                .iter()
                .filter_map(declaration)
                .map(|(symbol, _)| (symbol, symbol))
                .collect();
            let names = self.include_imports(&unit.imports, &declared, package)?;
            resolve_names(&mut unit.statements, &declared, &names, &mut self.types);
            self.stack.pop();
        }
        self.statements.extend(unit.statements);
        Ok(())
    }

    fn include_imports(
        &mut self,
        imports: &[Import],
        declared: &Names,
        package: Option<&str>,
    ) -> Result<Names, ImportError> {
        let mut visible = declared.clone();
        for import in imports {
            if import.names.is_empty() {
                return Err(report(import.span, "An import must list at least one name"));
            }
            let ModuleFile {
                module,
                path,
                package,
            } = self.discover(import, package)?;
            self.read_module(&module, &path, import.span, package.as_deref())?;
            let exports = &self.loaded[&path];
            for &name in &import.names {
                let Some(&(resolved, public)) = exports.get(&name) else {
                    return Err(report(
                        import.span,
                        format!("Module {module} does not declare {name}"),
                    ));
                };
                if !public {
                    return Err(report(
                        import.span,
                        format!("{name} is private in module {module}"),
                    ));
                }
                match visible.entry(name) {
                    Entry::Occupied(_) => {
                        return Err(report(
                            import.span,
                            format!("Duplicate name {name} in import"),
                        ));
                    }
                    Entry::Vacant(binding) => {
                        binding.insert(resolved);
                    }
                }
            }
        }
        Ok(visible)
    }

    fn discover(
        &self,
        import: &Import,
        source_package: Option<&str>,
    ) -> Result<ModuleFile, ImportError> {
        let pieces = import
            .path
            .iter()
            .map(|name| name.as_str())
            .collect::<Vec<_>>();
        let name = pieces.join("::");
        let (package, file) = if let Some((project, source)) = self.project.zip(source_package) {
            let (pkg, file) = project.resolve_import(source, &pieces);
            (Some(pkg), file)
        } else {
            (None, packages::source_file(&self.root, &pieces))
        };
        let canonical = file.canonicalize().map_err(|err| {
            report(
                import.span,
                format!("Cannot find module {name} ({}): {err}", file.display()),
            )
        })?;
        let allowed = if let Some((project, target)) = self.project.zip(package.as_deref()) {
            project.permits_source(target, &canonical)
        } else {
            canonical.starts_with(&self.root)
        };
        if !allowed {
            return Err(report(
                import.span,
                format!("Module {name} resolves outside the project root"),
            ));
        }
        if let Some(start) = self.stack.iter().position(|active| active == &canonical) {
            let cycle = self.stack[start..]
                .iter()
                .chain([&canonical])
                .map(|p| {
                    p.strip_prefix(&self.root)
                        .unwrap_or(p)
                        .display()
                        .to_string()
                })
                .collect::<Vec<_>>();
            return Err(report(
                import.span,
                format!("Cyclic module import: {}", cycle.join(" -> ")),
            ));
        }
        Ok(ModuleFile {
            module: name,
            path: canonical,
            package,
        })
    }

    fn read_module(
        &mut self,
        module: &str,
        path: &Path,
        imported_at: SimpleSpan,
        package: Option<&str>,
    ) -> Result<(), ImportError> {
        if self.loaded.contains_key(path) {
            return Ok(());
        }
        let file = FileId::intern(&path.display().to_string());
        self.stack.push(path.to_path_buf());
        let mut unit = self.read_file(path, file, imported_at)?;
        self.document(Some(module), package, &unit);
        let mut local = Names::new();
        let mut exports = Exports::new();
        let canonical_module = package.map(|pkg| {
            let rel = packages::portable_path(
                self.project
                    .and_then(|p| path.strip_prefix(p.root_dir()).ok())
                    .unwrap_or(path),
            );
            format!("{pkg}::{rel}")
        });
        for statement in &unit.statements {
            let permitted = match &statement.kind {
                StmtKind::Fn(f) => !f.prototype.is_extern,
                StmtKind::Struct(_) | StmtKind::Protocol(_) | StmtKind::Type(..) => true,
                _ => false,
            };
            if !permitted {
                return Err(report(
                    statement.span,
                    "Imported modules may contain functions with bodies, types, and protocols, not executable statements or extern declarations",
                ));
            }
            let (name, public) = declaration(statement).unwrap();
            // '$' is not an identifier character. The separator cannot occur
            // in a source name, so distinct module/name pairs stay distinct.
            let identity = match &canonical_module {
                Some(key) => format!("$pkg${key}${name}"),
                None => format!("$module${module}${name}"),
            };
            let resolved = Symbol::intern(&identity);
            if local.insert(name, resolved).is_some() {
                return Err(report(
                    statement.span,
                    format!("Duplicate name {name} in module {module}"),
                ));
            }
            exports.insert(name, (resolved, public));
        }
        let visible = self.include_imports(&unit.imports, &local, package)?;
        resolve_names(&mut unit.statements, &local, &visible, &mut self.types);
        self.statements.extend(unit.statements);
        self.loaded.insert(path.to_path_buf(), exports);
        self.stack.pop();
        Ok(())
    }
}
